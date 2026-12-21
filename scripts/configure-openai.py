#!/usr/bin/env python3
"""Run interactively as the bunker Netward service user. No network access."""
import getpass
import json
import os
from pathlib import Path
import re
import sys
import tempfile
from urllib.parse import urlsplit
import warnings

DEFAULT = "https://api.openai.com/v1/chat/completions"


def save(folder, owner, model, endpoint, key):
    os.umask(0o077)
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    if (folder.is_symlink() or folder.stat().st_uid != os.getuid()
            or folder.stat().st_mode & 0o077):
        raise SystemExit("請先確認專用目錄為服務帳號所有且權限為 0700。")
    if not re.fullmatch(r"[!-~]+", key):
        raise SystemExit("Key 格式不符，設定未變更。")
    payload = json.dumps(dict(owner=owner, model=model, endpoint=endpoint, key=key))
    if len(payload) > 8192:
        raise SystemExit("設定過長。")
    with tempfile.NamedTemporaryFile(mode="w", dir=folder, delete=False) as f:
        try:
            f.write(payload)
            f.flush()
            os.fsync(f.fileno())
            os.replace(f.name, folder / "openai.json")
        finally:
            Path(f.name).unlink(missing_ok=True)


def main():
    if not sys.stdin.isatty() or len(sys.argv) != 1:
        raise SystemExit("請在私人互動終端執行，勿傳參數或管線。")
    warnings.simplefilter("error", getpass.GetPassWarning)
    owner = input("允許使用 AI 的 Netward 登入 Email：").strip().lower()
    model = input("模型 [gpt-4.1-mini]：").strip() or "gpt-4.1-mini"
    endpoint = input("完整 Endpoint [" + DEFAULT + "]：").strip() or DEFAULT
    url = urlsplit(endpoint)
    if (not re.fullmatch(r"[^@\s]+@[^@\s]+", owner)
            or not re.fullmatch(r"[a-zA-Z0-9_.][a-zA-Z0-9_.-]{0,254}", model)
            or url.scheme != "https" or not url.hostname or url.username is not None
            or not url.path.endswith("/chat/completions") or "?" in endpoint
            or "#" in endpoint or "\\" in endpoint or any(c.isspace() for c in endpoint)):
        raise SystemExit("請核對帳號、模型及 HTTPS Chat Completions 網址。")
    if endpoint != DEFAULT and input("自訂服務將收到 Key。請再次輸入可信主機名確認：") != url.hostname:
        raise SystemExit("已取消。")
    folder = Path.home() / ".config/netward"
    if (folder / "openai.json").exists() and input("取代原有 AI 設定？輸入 YES 確認：") != "YES":
        raise SystemExit("已取消。")
    save(folder, owner, model, endpoint, getpass.getpass("OpenAI API Key（不顯示）："))
    print("已儲存。請回 Netward 重新開啟 AI 自動整理。尚未發送模型請求。")


if __name__ == "__main__":
    main()
