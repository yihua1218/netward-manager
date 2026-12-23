#!/usr/bin/env python3
"""Collect explicitly configured ingress evidence into Netward's read-only snapshot file."""
import argparse
import datetime as dt
import fcntl
import hashlib
import hmac
import http.client
import ipaddress
import json
import os
import re
import socket
import ssl
import tempfile
import time
import uuid
from pathlib import Path
from urllib.parse import urlencode, urlsplit

SCHEMA = "netward.ingress/v1"
LIMIT = 2 * 1024 * 1024
TIMEOUT = 8
SOURCES = {"cloudflare-dns", "he-ddns", "haproxy", "http-tls-probe"}
ROUTE_FIELDS = ("id", "host", "network", "port", "method", "path", "owner")
MATCH_FIELDS = ("host", "network", "port", "method", "path")
UNKNOWN_FIELDS = ("dns", "edge", "sni", "backend")
DOMAIN = re.compile(r"(?=.{1,253}$)(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", re.I)


def timestamp():
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")


def age_seconds(recent, past):
    return (dt.datetime.fromisoformat(recent) - dt.datetime.fromisoformat(past)).total_seconds()


def domain(value):
    result = value.rstrip(".").lower()
    if not DOMAIN.fullmatch(result):
        raise ValueError("invalid DNS name")
    return result


def safe_label(value):
    if not isinstance(value, str) or not value or len(value) > 256 or any(
        not char.isprintable() for char in value
    ):
        raise ValueError("invalid receipt label")
    return value


def bounded_json(data):
    if len(data) > LIMIT:
        raise ValueError("receipt exceeds size limit")
    return json.loads(data)


def private_path(value):
    location = Path(value)
    if not location.is_absolute():
        raise ValueError("receipt paths must be absolute")
    location = location.resolve()
    if any((parent / ".git").exists() for parent in location.parents):
        raise ValueError("runtime inputs and outputs must live outside Git")
    return location


def file_bytes(value):
    path = private_path(value)
    if not path.is_file():
        raise ValueError("not a regular file")
    with path.open("rb") as source:
        return source.read(LIMIT + 1)


def record_value(kind, value):
    if kind == "CNAME":
        return domain(value)
    ip = ipaddress.ip_address(value)
    if ip.version != {"A": 4, "AAAA": 6}[kind]:
        raise ValueError("wrong DNS address family")
    return str(ip)


def cloudflare_export(spec, route):
    # Consume the JSON records array from a read-only export. An omitted export
    # remains unknown. This collector has no Cloudflare token or write client.
    zone = domain(spec["zone"])
    observed_at = spec["captured_at"]
    age = age_seconds(timestamp(), observed_at)
    if age < -60 or age > spec.get("max_age_seconds", 86400):
        raise ValueError("Cloudflare export is outside the freshness window")
    name = domain(route["host"])
    if name != zone and not name.endswith("." + zone):
        raise ValueError("record is outside the configured zone")
    payload = bounded_json(file_bytes(spec["export"]))
    if isinstance(payload, dict) and payload.get("success") is False:
        raise ValueError("unsuccessful Cloudflare export")
    pagination = payload.get("result_info", {}) if isinstance(payload, dict) else {}
    if pagination.get("total_pages", 1) != 1:
        raise ValueError("export must contain all selected records")
    records = payload["result"] if isinstance(payload, dict) else payload
    matches = []
    for record in records:
        kind = record.get("type")
        if kind not in {"A", "AAAA", "CNAME"} or record.get("name", "").rstrip(".").lower() != name:
            continue
        target = record_value(kind, record["content"])
        proxy = record.get("proxied")
        proxy_label = "proxied" if proxy is True else "DNS-only" if proxy is False else "proxy unknown"
        matches.append(f"{kind} {target} ({proxy_label})")
    if not matches:
        return "unknown", {}, "no matching typed record in export", observed_at
    return "observed", {"dns": safe_label("; ".join(sorted(set(matches))))}, "matched exact export record", observed_at


def doh_lookup(name, kind):
    connection = http.client.HTTPSConnection("dns.google", 443, timeout=TIMEOUT)
    try:
        connection.request("GET", "/resolve?" + urlencode({"name": name, "type": kind}))
        response = connection.getresponse()
        if response.status != 200:
            raise ValueError("DNS resolver unavailable")
        return bounded_json(response.read(LIMIT + 1))
    finally:
        connection.close()


def he_external(spec, _route):
    name = domain(spec["name"])
    answers = []
    for kind, code in [("A", 1), ("AAAA", 28)]:
        response = doh_lookup(name, kind)
        if response["Status"] != 0:
            raise ValueError("DNS answer unavailable")
        for answer in response.get("Answer", []):
            if answer["name"].rstrip(".").lower() == name and answer["type"] == code:
                answers.append(f"{kind} {record_value(kind, answer['data'])}")
    if not answers:
        return "unknown", {}, "no external A/AAAA answer", timestamp()
    return "observed", {}, safe_label(f"{name}: " + ", ".join(sorted(set(answers)))), timestamp()


def host_receipt(spec, route):
    data = file_bytes(spec["file"])
    digest = hashlib.sha256(data).hexdigest()
    if "sha256" in spec and not hmac.compare_digest(digest, spec["sha256"].lower()):
        raise ValueError("receipt integrity mismatch")
    payload = bounded_json(data)
    if payload["schema"] != "netward.host-receipt/v1" or payload["agent"] != spec["agent"]:
        raise ValueError("unexpected receipt issuer")
    if payload["source"] != spec["kind"]:
        raise ValueError("unexpected receipt source")
    age = age_seconds(timestamp(), payload["observed_at"])
    if age < -60 or age > spec.get("max_age_seconds", 86400):
        raise ValueError("receipt is outside the freshness window")
    matches = [entry for entry in payload["routes"] if all(entry[key] == route[key] for key in MATCH_FIELDS)]
    if len(matches) != 1:
        return "unknown", {}, "exact selector missing or ambiguous in receipt", payload["observed_at"]
    row = matches[0]
    fields = {key: safe_label(row[key]) for key in ("edge", "sni", "backend")}
    canonical = json.dumps(fields, sort_keys=True, separators=(",", ":")).encode()
    selector_digest = hashlib.sha256(canonical).hexdigest()
    return "observed", fields, f"selector-sha256:{selector_digest}", payload["observed_at"]


def probe_address(host, port, allowed):
    records = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
    addresses = {ipaddress.ip_address(record[4][0]) for record in records}
    if allowed:
        pin = ipaddress.ip_address(allowed)
        if pin not in addresses:
            raise ValueError("probe address did not match the configured pin")
        return str(pin)
    if not addresses or any(not address.is_global for address in addresses):
        raise ValueError("non-public probe target requires an explicit address pin")
    return str(sorted(addresses, key=lambda address: (address.version, int(address)))[0])


def http_probe(spec, route):
    url = urlsplit(spec["url"])
    port = url.port or {"http": 80, "https": 443}.get(url.scheme)
    path = url.path or "/"
    if (
        (url.scheme, port) not in {("http", 80), ("https", 443)}
        or not url.hostname
        or domain(url.hostname) != domain(route["host"])
        or port != route["port"]
        or url.username is not None or url.password is not None or url.query or url.fragment
        or not path.startswith("/") or path.startswith("//")
    ):
        raise ValueError("probe URL does not match the explicitly configured route")
    expected_path = spec.get("health_path", route["path"])
    if path != expected_path:
        raise ValueError("probe path differs from the configured health path")
    expected = spec.get("expected_status", [200])
    if not expected or any(type(code) is not int or not 100 <= code <= 599 for code in expected):
        raise ValueError("invalid expected HTTP status")
    address = probe_address(url.hostname, port, spec.get("pinned_address"))
    factory = http.client.HTTPSConnection if url.scheme == "https" else http.client.HTTPConnection
    connection = factory(url.hostname, port, timeout=TIMEOUT)
    # Pin the resolved address without changing the HTTP Host or TLS SNI.
    connection._create_connection = lambda _address, timeout, source_address: socket.create_connection(
        (address, port), timeout, source_address
    )
    try:
        connection.connect()
        expiry = None
        if url.scheme == "https":
            raw = connection.sock.getpeercert()["notAfter"]
            expiry = dt.datetime.fromtimestamp(ssl.cert_time_to_seconds(raw), dt.timezone.utc).isoformat()
        connection.request("HEAD", path)
        status = connection.getresponse().status
        return "verified", {"health": "healthy" if status in expected else "unhealthy",
                            "tls_expiry": expiry}, f"HEAD {status}; no redirects followed", timestamp()
    finally:
        connection.close()


ADAPTERS = {
    "cloudflare-dns": cloudflare_export,
    "he-ddns": he_external,
    "haproxy": host_receipt,
    "http-tls-probe": http_probe,
}


def observe(route, previous, now):
    specs = route["sources"]
    kinds = {spec["kind"] for spec in specs}
    if not kinds <= SOURCES or len(kinds) != len(specs):
        raise ValueError("invalid or duplicate adapter for route")
    row = {key: route[key] for key in ROUTE_FIELDS}
    row.update(dict.fromkeys(UNKNOWN_FIELDS, "unknown"))
    if previous and not all(previous[key] == row[key] for key in MATCH_FIELDS):
        previous = None
    if previous:
        if "cloudflare-dns" in kinds:
            row["dns"] = previous["dns"]
        if "haproxy" in kinds:
            row.update({key: previous[key] for key in ("edge", "sni", "backend")})
        if "http-tls-probe" in kinds:
            row.update({key: previous[key] for key in ("tls_expiry", "last_verified")})
    retained = {
        evidence["source"]: evidence for evidence in (previous or {}).get("observations", [])
        if evidence["state"] in {"observed", "verified"}
    }
    row.setdefault("tls_expiry", None)
    row.setdefault("last_verified", None)
    row.update(health="unknown", confidence="unknown", source="Configured evidence sources", observations=[])
    for spec in specs:
        kind = spec["kind"]
        try:
            state, fields, revision, observed_at = ADAPTERS[kind](spec, route)
        except (OSError, ValueError, KeyError, TypeError, AttributeError, http.client.HTTPException):
            state, fields, revision, observed_at = "unknown", {}, "source unavailable or rejected", now
        row.update(fields)
        if state == "verified":
            row["last_verified"] = observed_at
            row["confidence"] = "verified"
        elif state == "observed" and row["confidence"] != "verified":
            row["confidence"] = "observed"
        if state == "unknown" and kind in retained:
            row["observations"].append(retained[kind])
        row["observations"].append({
            "source": kind, "state": state, "observed_at": observed_at, "revision": revision,
        })
    return row


def atomically_write(destination, payload):
    with tempfile.NamedTemporaryFile(dir=destination.parent, delete=False) as temporary:
        name = temporary.name
        try:
            temporary.write(payload)
            temporary.flush()
            os.fsync(temporary.fileno())
            temporary.close()
            os.replace(name, destination)
            directory = os.open(destination.parent, os.O_RDONLY)
            try:
                os.fsync(directory)
            finally:
                os.close(directory)
        finally:
            Path(name).unlink(missing_ok=True)


def collect_once(settings):
    destination = private_path(settings["output"])
    retention = settings.get("retention", 20)
    if type(retention) is not int or not 1 <= retention <= 100:
        raise ValueError("retention must be between 1 and 100")
    routes = settings["routes"]
    for route in routes:
        for key in ROUTE_FIELDS:
            if key != "port":
                safe_label(route[key])
        candidate = route["host"].removeprefix("*.")
        domain(candidate)
        if type(route["port"]) is not int or route["port"] not in {80, 443}:
            raise ValueError("only TCP 80 and 443 are accepted")
        if not route["path"].startswith("/") and route["path"] != "unknown":
            raise ValueError("invalid route path")
    ids = {route["id"] for route in routes}
    if len(ids) != len(routes):
        raise ValueError("duplicate configured route ID")
    lock = destination.with_name(destination.name + ".lock")
    with lock.open("ab") as guard:
        fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        prior = bounded_json(file_bytes(destination)) if destination.exists() else {"schema": SCHEMA, "snapshots": []}
        if prior["schema"] != SCHEMA:
            raise ValueError("unsupported existing snapshot schema")
        snapshots = prior["snapshots"]
        previous = {row["id"]: row for row in snapshots[0]["rows"]} if snapshots else {}
        now = timestamp()
        snapshot = {"at": now, "id": uuid.uuid4().hex, "rows": [
            observe(route, previous.get(route["id"]), now) for route in routes
        ]}
        snapshots = [snapshot, *snapshots[:retention - 1]]
        payload = json.dumps({"schema": SCHEMA, "snapshots": snapshots}, ensure_ascii=False).encode()
        while len(payload) > LIMIT and len(snapshots) > 1:
            snapshots.pop()
            payload = json.dumps({"schema": SCHEMA, "snapshots": snapshots}, ensure_ascii=False).encode()
        if len(payload) > LIMIT:
            raise ValueError("new snapshot exceeds the API size cap")
        atomically_write(destination, payload)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", required=True)
    parser.add_argument("--every", type=int, help="seconds between runs; omit for one run")
    args = parser.parse_args()
    if args.every is not None and args.every < 60:
        parser.error("--every must be at least 60 seconds")
    os.umask(0o077)
    while True:
        try:
            collect_once(bounded_json(file_bytes(args.config)))
        except (OSError, ValueError, KeyError, TypeError):
            # Keep errors independent of credentials, paths and private data.
            print("Ingress collection skipped or failed; inspect the local configuration.", flush=True)
            if args.every is None:
                return 1
        if args.every is None:
            return 0
        time.sleep(args.every)


if __name__ == "__main__":
    raise SystemExit(main())
