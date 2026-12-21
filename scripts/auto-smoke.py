"""Isolated CLI smoke; uses a synthetic mailbox and IPv4 loopback only."""
import hashlib
import http.cookiejar
import json
import os
from pathlib import Path
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.request
import uuid
from contextlib import ExitStack

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/debug/netward"
DEMO = sys.argv[1:] == ["--demo"]
EMAIL = "demo@netward.invalid"


def wait_for(check, seconds=16):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        if check():
            return
        time.sleep(.15)
    raise RuntimeError(f"Timeout checking {check.__name__}")


def run(stack):
    root = Path(tempfile.mkdtemp(prefix="netward-sandbox-")) if DEMO else Path(
        stack.enter_context(tempfile.TemporaryDirectory()))
    env = {"PATH": "/usr/bin:/bin", "HOME": str(root)}
    if DEMO:
        shutil.copytree(ROOT / "frontend/dist", root / "frontend/dist")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        bind = "127.0.0.1:" + str(sock.getsockname()[1])
    url = "http://" + bind
    server = subprocess.Popen([BIN, "server", "--bind", bind], cwd=root, env=env)
    stack.callback(server.wait)
    stack.callback(server.terminate)
    db = root / "data/netward.sqlite"
    wait_for(lambda: db.is_file() or server.poll() is not None)
    assert server.poll() is None
    con = sqlite3.connect(db)
    stack.callback(con.close)
    wait_for(lambda: con.execute("SELECT 1 FROM sqlite_master WHERE name='pending_login'").fetchone())
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}),
        urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

    def ready():
        assert server.poll() is None
        try:
            return opener.open(url + "/api/about", timeout=1).status == 200
        except OSError:
            return False
    wait_for(ready)

    def api(path, body=None, method=None):
        req = urllib.request.Request(url + "/api/" + path,
            data=None if body is None else json.dumps(body).encode(),
            headers={"Content-Type": "application/json"}, method=method)
        with opener.open(req, timeout=4) as resp:
            return json.loads(resp.read() or "null")

    def ticket():
        value = str(uuid.uuid4())
        now = int(time.time())
        with con:
            con.execute("INSERT INTO pending_login VALUES(?,?,?,?)",
                (EMAIL, hashlib.sha256(value.encode()).hexdigest(), now, now + 300))
        return value

    api("auth/verify", {"token": ticket()})
    rows = [dict(alias=name, host=f"192.0.2.{n+10}", user="operator", port=22,
                 source="sample", line=1+4*n, archived=False)
            for n, name in enumerate(["studio", "build", "router"])]
    rows[1].update(host=rows[0]["host"], port=8022)

    def publish(base, action="publish"):
        assert api("center", dict(action=action, base=base, entries=rows))["revision"] == base+1

    def auto(name, *args, code=None, check=True):
        return subprocess.run([BIN, "auto", "--directory", root / name, *args],
            input=code, text=True, env=env, cwd=root, check=check, timeout=12,
            capture_output=True)

    publish(0)
    names = ("demo-mac", "demo-linux")
    ids = {}
    for name in names:
        pair = api("devices", {"name": name})
        ids[name] = pair["id"]
        auto(name, "pair", "--server", url, code=pair["code"])
        assert pair["code"] not in json.dumps(api("devices"))
        assert con.execute("SELECT code_hash FROM sync_devices WHERE id=?",
                           (pair["id"],)).fetchone()[0] is None
        assert (root/name/".device.json").stat().st_mode & 0o077 == 0
        if DEMO:
            child = subprocess.Popen([BIN,"auto","--directory",root/name,"watch","--interval","8"],
                                     cwd=root,env=env)
            stack.callback(child.wait)
            stack.callback(child.terminate)
        else:
            auto(name, "start", "--interval", "5")
            stack.callback(auto, name, "stop", check=False)

    def synced(rev):
        return [d["revision"] for d in api("devices")] == [rev,rev]
    wait_for(lambda: synced(1))
    files = [root/n/"netward.conf" for n in names]
    assert files[0].read_bytes() == files[1].read_bytes()
    if DEMO:
        api("auth/logout", {})
        entry = root / "frontend/dist" / (uuid.uuid4().hex + ".html")
        entry.write_text('<meta name="referrer" content="no-referrer"><script>location.replace("/login#next=center&token='+ticket()+'")</script>')
        print("Netward demo",url+"/center",root,flush=True)
        print("Welcome",url+"/"+entry.name,flush=True)
        print("Ctrl+C stops both clients and the local preview.",flush=True)
        try:
            wait_for(lambda: not con.execute("SELECT 1 FROM pending_login").fetchone(),300)
        finally:
            entry.unlink(missing_ok=True)
        server.wait()
        return
    rows[0]["port"] = 2222
    publish(1, "draft")
    time.sleep(5.5)
    assert synced(1) and "2222" not in files[0].read_text()
    publish(2)
    wait_for(lambda: synced(3))
    assert "2222" in files[0].read_text() and files[0].read_bytes()==files[1].read_bytes()
    assert "2222" not in (root/names[0]/"netward.previous").read_text()
    print("PASS automatic update, backup, draft isolation",flush=True)
    server.terminate()
    server.wait()
    time.sleep(5.5)
    assert "2222" in files[0].read_text()
    assert "running" in auto(names[0],"status").stdout
    server = subprocess.Popen([BIN, "server", "--bind", bind], cwd=root, env=env)
    stack.callback(server.wait)
    stack.callback(server.terminate)
    wait_for(ready)
    rows[0]["port"] = 2223
    publish(3)
    wait_for(lambda: synced(4))
    assert "2223" in files[0].read_text()
    print("PASS offline retention and reconnect",flush=True)
    files[0].write_text("local edit")
    api("devices/"+ids[names[1]],method="DELETE")
    rows[0]["port"] = 2200
    publish(4)
    wait_for(lambda: api("devices")[0]["status"]=="local_change")
    wait_for(lambda: "stopped" in auto(names[1],"status").stdout)
    assert files[0].read_text()=="local edit" and "2200" not in files[1].read_text()
    auto(names[0],"stop")
    wait_for(lambda: "stopped" in auto(names[0],"status").stdout)
    print("PASS local changes protected, device revoked, worker stopped")


if __name__ == "__main__":
    os.umask(0o077)
    try:
        with ExitStack() as stack:
            run(stack)
    except KeyboardInterrupt:
        pass
