import datetime as dt
import fcntl
import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import MagicMock, patch

SCRIPT = Path(__file__).with_name("ingress-collect.py")
MODULE = importlib.util.spec_from_file_location("ingress_collect", SCRIPT)
collector = importlib.util.module_from_spec(MODULE)
MODULE.loader.exec_module(collector)


class CollectorTest(unittest.TestCase):
    def setUp(self):
        self.workspace = tempfile.TemporaryDirectory()
        self.addCleanup(self.workspace.cleanup)
        self.root = Path(self.workspace.name).resolve()
        self.destination = self.root / "snapshots.json"
        self.route = {"id": "portal", "host": "portal.example.test", "network": "public", "port": 443,
                      "method": "GET", "path": "/", "owner": "fixture", "sources": []}
        self.settings = {"output": str(self.destination), "retention": 2, "routes": [self.route]}

    def snapshot(self):
        return json.loads(self.destination.read_text())["snapshots"]

    def write_json(self, filename, document):
        file = self.root / filename
        file.write_text(json.dumps(document))
        return str(file)

    def test_cli_reads_reviewed_exports_and_unknown_missing_source(self):
        export = self.write_json("export.json", {"success": True, "result": [
            {"type": "CNAME", "name": "portal.example.test", "content": "edge.example.test", "proxied": True},
            {"type": "TXT", "name": "portal.example.test", "content": "SYNTHETIC_SECRET"},
            {"type": "A", "name": "foreign.invalid", "content": "192.0.2.1"},
        ]})
        receipt = self.write_json("receipt.json", {"schema": "netward.host-receipt/v1", "agent": "fixture-router",
            "source": "haproxy", "observed_at": collector.timestamp(), "routes": [
                {**self.route, "edge": "fixture edge", "sni": self.route["host"], "backend": "fixture service",
                 "password": "SYNTHETIC_SECRET"},
            ]})
        self.route["sources"] = [
            {"kind": "cloudflare-dns", "export": export, "zone": "example.test", "captured_at": collector.timestamp()},
            {"kind": "haproxy", "file": receipt, "agent": "fixture-router"},
        ]
        position = self.write_json("config.json", self.settings)
        subprocess.run([sys.executable, str(SCRIPT), "--config", position], check=True)
        row = self.snapshot()[0]["rows"][0]
        self.assertEqual(row["dns"], "CNAME edge.example.test (proxied)")
        self.assertEqual(row["backend"], "fixture service")
        self.assertIsNone(row["last_verified"])
        self.assertEqual(self.destination.stat().st_mode & 0o777, 0o600)
        self.assertNotIn("SYNTHETIC_SECRET", self.destination.read_text())
        self.route["sources"][1]["file"] = str(self.root / "missing.json")
        collector.collect_once(self.settings)
        latest, former = self.snapshot()
        self.assertEqual(latest["rows"][0]["backend"], former["rows"][0]["backend"])
        self.assertEqual(latest["rows"][0]["observations"][-1]["state"], "unknown")
        self.assertEqual(latest["rows"][0]["observations"][-2]["revision"],
                         former["rows"][0]["observations"][-1]["revision"])

    def test_probe_results_expiry_and_retention(self):
        expiry = "2027-02-15T01:00:00+00:00"
        self.route["sources"] = [{"kind": "http-tls-probe", "url": "https://portal.example.test/"}]
        with patch.dict(collector.ADAPTERS, {"http-tls-probe": lambda *_: (
            "verified", {"health": "healthy", "tls_expiry": expiry}, "HEAD 200", collector.timestamp(),
        )}):
            collector.collect_once(self.settings)
            collector.collect_once(self.settings)
        verified = self.snapshot()[0]["rows"][0]["last_verified"]
        with patch.dict(collector.ADAPTERS, {"http-tls-probe": lambda *_: (
            "unknown", {}, "timeout", collector.timestamp()
        )}):
            collector.collect_once(self.settings)
        latest, last_good = self.snapshot()
        self.assertEqual(latest["rows"][0]["health"], "unknown")
        self.assertEqual(latest["rows"][0]["last_verified"], verified)
        self.assertEqual(latest["rows"][0]["tls_expiry"], expiry)
        self.assertEqual(last_good["rows"][0]["health"], "healthy")

    def test_he_external_does_not_promote_unrelated_records(self):
        def resolve(name, kind):
            if kind == "AAAA":
                return {"Status": 0, "Answer": []}
            return {"Status": 0, "Answer": [
                {"name": name + ".", "type": 1, "data": "192.0.2.44"},
                {"name": "foreign.invalid.", "type": 1, "data": "192.0.2.45"},
            ]}
        with patch.object(collector, "doh_lookup", side_effect=resolve):
            status, fields, revision, _ = collector.he_external({"name": "edge.example.test"}, self.route)
        self.assertEqual(status, "observed")
        self.assertEqual(fields, {})
        self.assertIn("192.0.2.44", revision)
        self.assertNotIn("192.0.2.45", revision)

    def test_probe_does_not_connect_to_disallowed_target(self):
        for url in ["https://arbitrary.invalid/", "https://portal.example.test:444/",
                    "https://portal.example.test/?token=redacted", "https://portal.example.test/elsewhere"]:
            with patch.object(collector, "probe_address") as resolve, self.assertRaises(ValueError):
                collector.http_probe({"url": url}, self.route)
            resolve.assert_not_called()
        answers = [(None, None, None, None, ("127.0.0.1", 443))]
        with patch.object(collector.socket, "getaddrinfo", return_value=answers):
            with self.assertRaises(ValueError):
                collector.probe_address("portal.example.test", 443, None)
            self.assertEqual(collector.probe_address("portal.example.test", 443, "127.0.0.1"), "127.0.0.1")

    def test_https_probe_reports_leaf_expiry_and_never_follows_redirect(self):
        connection = MagicMock()
        connection.sock.getpeercert.return_value = {"notAfter": "Feb 15 01:00:00 2027 GMT"}
        connection.getresponse.return_value.status = 302
        with patch.object(collector, "probe_address", return_value="192.0.2.19"), patch.object(
            collector.http.client, "HTTPSConnection", return_value=connection
        ) as factory:
            state, fields, revision, _ = collector.http_probe({"url": "https://portal.example.test/"}, self.route)
        factory.assert_called_once_with("portal.example.test", 443, timeout=collector.TIMEOUT)
        connection.request.assert_called_once_with("HEAD", "/")
        self.assertEqual(state, "verified")
        self.assertEqual(fields, {"health": "unhealthy", "tls_expiry": "2027-02-15T01:00:00+00:00"})
        self.assertIn("302", revision)

    def test_locked_or_failed_write_never_replaces_last_snapshot(self):
        collector.collect_once(self.settings)
        previous = self.destination.read_bytes()
        with self.destination.with_name("snapshots.json.lock").open("ab") as guard:
            fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
            with self.assertRaises(BlockingIOError):
                collector.collect_once(self.settings)
        with patch.object(collector.os, "replace", side_effect=OSError("fixture write failure")):
            with self.assertRaises(OSError):
                collector.collect_once(self.settings)
        self.assertEqual(self.destination.read_bytes(), previous)
        self.assertEqual(sorted(file.name for file in self.root.iterdir()),
                         ["snapshots.json", "snapshots.json.lock"])

    def test_bad_receipt_and_bad_config_leave_no_false_success(self):
        date = (dt.datetime.now(dt.timezone.utc) - dt.timedelta(days=5)).isoformat()
        file = self.write_json("old.json", {"schema": "netward.host-receipt/v1", "agent": "fixture-router",
            "source": "haproxy", "observed_at": date, "routes": []})
        spec = {"kind": "haproxy", "file": file, "agent": "fixture-router"}
        with self.assertRaises(ValueError):
            collector.host_receipt(spec, self.route)
        with self.assertRaises(ValueError):
            collector.host_receipt({**spec, "sha256": "f" * 64}, self.route)
        collector.collect_once(self.settings)
        before = self.destination.read_bytes()
        with self.assertRaises(ValueError):
            collector.collect_once({**self.settings, "routes": [self.route, self.route]})
        self.assertEqual(self.destination.read_bytes(), before)


if __name__ == "__main__":
    unittest.main()
