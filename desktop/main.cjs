const {
  app,
  BrowserWindow,
  ipcMain,
  shell,
  safeStorage,
  session,
  dialog,
} = require("electron");
const { join } = require("node:path");
const fs = require("node:fs");
const crypto = require("node:crypto");
const { isIP } = require("node:net");
const { pathToFileURL } = require("node:url");
const index = join(__dirname, "ui", "index.html");
const appIcon = join(__dirname, "assets", "icon.png");
const remote = "https://netward.yihua.app";
let main,
  vault,
  seed = [],
  synchronizing = false,
  pairing = false,
  device,
  status = "尚未配對",
  saving = false;
function atomic(path, data) {
  const temp = path + "." + crypto.randomUUID();
  fs.writeFileSync(temp, data, { mode: 0o600, flag: "wx" });
  fs.renameSync(temp, path);
}
async function readPrivate(file, initial) {
  const p = join(vault, file);
  if (!fs.existsSync(p)) return initial;
  return JSON.parse(
    (await safeStorage.decryptStringAsync(fs.readFileSync(p))).result,
  );
}
async function writePrivate(file, value) {
  if (!(await safeStorage.isAsyncEncryptionAvailable()))
    throw Error("OS encryption unavailable");
  atomic(
    join(vault, file),
    await safeStorage.encryptStringAsync(JSON.stringify(value)),
  );
}
function local(method, fn) {
  ipcMain.handle(method, (e, ...args) => {
    if (
      e.senderFrame !== main?.webContents.mainFrame ||
      e.senderFrame.url !== pathToFileURL(index).href
    )
      throw Error("invalid frame");
    return fn(...args);
  });
}
local("read", async (revision) => {
  const versions = await readPrivate("history", []);
  const current = versions[(revision ?? versions.length) - 1];
  return {
    entries: current?.entries ?? seed,
    seeded: !versions.length && seed.length > 0,
    review_only: true,
    head: versions.length,
    live: 0,
    clients: [],
    inventory: [],
    config: "",
    history: versions
      .map(({ created }, i) => ({ created, revision: i + 1, published: false }))
      .reverse(),
  };
});
local("save", async (base, entries) => {
  if (
    saving ||
    !Array.isArray(entries) ||
    entries.length > 2000 ||
    JSON.stringify(entries).length > 1500000
  )
    throw Error("invalid draft");
  saving = true;
  try {
    const versions = await readPrivate("history", []);
    if (base !== versions.length) throw Error("reload draft");
    versions.push({ created: new Date().toISOString(), entries });
    await writePrivate("history", versions);
    seed = [];
    return true;
  } finally {
    saving = false;
  }
});
local("online", () => shell.openExternal(remote + "/center"));
async function request(action, token, body) {
  const r = await fetch(remote + "/api/device/" + action, {
    method: "POST",
    redirect: "error",
    headers: {
      Authorization: "Bearer " + token,
      "Content-Type": "application/json",
    },
    body: body ? JSON.stringify(body) : undefined,
    signal: AbortSignal.timeout(action === "ai-merge" ? 45000 : 15000),
  });
  if (action.startsWith("ai-") && !r.ok)
    throw Object.assign(Error("AI unavailable"), { status: r.status });
  if (r.status === 401) throw Error("revoked");
  if (!r.ok) throw Error("unavailable");
  return r.json();
}
// AI pairing never enables file synchronization. Only opaque picks reach the page.
local("ai", async (action, value) => {
  try {
    if (action === "pair") {
      if (
        typeof value !== "string" ||
        !/^[a-f0-9]{64}$/.test(value) ||
        !(await safeStorage.isAsyncEncryptionAvailable())
      )
        return { status: 400 };
      const r = await request("ai-pair", value);
      if (!/^[a-f0-9]{64}$/.test(r.token) || typeof r.id !== "string")
        return { status: 502 };
      await writePrivate("ai-device", { id: r.id, token: r.token });
      return { status: 200, id: r.id };
    }
    const d = await readPrivate("ai-device", null);
    if (!d) return { status: 401 };
    if (action === "status") return { status: 200, id: d.id };
    if (action !== "merge" || !Array.isArray(value)) return { status: 400 };
    const r = await request("ai-merge", d.token, value);
    return { status: 200, picks: r.picks };
  } catch (e) {
    return { status: e.status || 503 };
  }
});
const hash = (s) => crypto.createHash("sha256").update(s).digest("hex");
const dir = () => join(app.getPath("home"), ".netward", "desktop");
function render(entries) {
  const names = new Set();
  let text = "# Netward Desktop\n";
  const atom = /^[a-zA-Z0-9_.][a-zA-Z0-9_.-]{0,254}$/;
  for (const e of entries) {
    if (
      e.archived ||
      e.fallback ||
      ![e.alias, e.host].every(
        (v) => typeof v === "string" && (atom.test(v) || isIP(v)),
      ) ||
      names.has(e.alias.toLowerCase())
    )
      throw Error("invalid");
    names.add(e.alias.toLowerCase());
    text += "\nHost " + e.alias + "\n  HostName " + e.host + "\n";
    for (const [key, value, valid] of [
      ["Port", e.port, (v) => Number.isInteger(v) && v > 0 && v <= 65535],
      ["User", e.user, (v) => atom.test(v)],
      [
        "IdentityFile",
        e.identity,
        (v) => /^[A-Za-z0-9_./~][A-Za-z0-9_./~-]*$/.test(v),
      ],
      [
        "ProxyJump",
        e.jump,
        (v) =>
          v
            .split(",")
            .every((item) =>
              /^(?:[\w.][\w.-]*@)?[\w.][\w.-]*(?::[0-9]+)?$/.test(item),
            ),
      ],
    ]) {
      if (value == null) continue;
      if (
        (key !== "Port" &&
          (typeof value !== "string" || /[\r\n]/.test(value))) ||
        !valid(value)
      )
        throw Error("invalid");
      text += "  " + key + " " + value + "\n";
    }
  }
  return text + "\nHost *\n";
}
async function sync() {
  if (!device || device.paused || synchronizing) return;
  synchronizing = true;
  const report = (code) =>
    request("poll", device.token, { revision: device.revision, status: code });
  try {
    const folder = dir(),
      path = join(folder, "netward.conf");
    fs.mkdirSync(folder, { recursive: true, mode: 0o700 });
    if (
      !fs.lstatSync(folder).isDirectory() ||
      (process.platform !== "win32" && fs.statSync(folder).mode & 0o077)
    )
      throw Error("invalid");
    const read = () => {
      const m = fs.lstatSync(path, { throwIfNoEntry: false });
      if (m && !m.isFile()) throw Error("invalid");
      return m ? fs.readFileSync(path, "utf8") : null;
    };
    const old = read();
    if ((old === null ? "" : hash(old)) !== device.hash) {
      status = "本機有修改，已暫停覆寫";
      await report("local_change");
      return;
    }
    const data = await report("ok");
    if (!Number.isSafeInteger(data.revision) || data.revision < device.revision)
      throw Error("invalid");
    if (data.revision > device.revision) {
      if (data.entries.some((e) => e.fallback)) {
        status = "備援版需使用有允許選路的 CLI";
        await report("routing_disabled");
        return;
      }
      const text = render(data.entries);
      if (read() !== old) throw Error("invalid");
      if (old !== null && text !== old)
        atomic(join(folder, "netward.previous"), old);
      if (text !== old) atomic(path, text);
      device = {
        ...device,
        revision: data.revision,
        hash: hash(text),
        lastReceivedAt: new Date().toISOString(),
      };
      await writePrivate("device", device);
      await report("ok");
    }
    status = device.revision ? "已同步 v" + device.revision : "等待首次發布";
  } catch (e) {
    if (e.message === "revoked") {
      status = "授權已撤銷或過期";
      device = null;
      fs.rmSync(join(vault, "device"), { force: true });
    } else if (e.message === "invalid") {
      status = "不支援的設定或本機目錄，保留舊版";
      await report("invalid").catch(() => {});
    } else status = "同步失敗，稍後重試";
  } finally {
    synchronizing = false;
  }
}
local("status", () => ({
  status,
  paired: !!device,
  paused: device?.paused,
  path: join(dir(), "netward.conf"),
  revision: device?.revision,
  lastReceivedAt: device?.lastReceivedAt,
}));
local("pair", async (code) => {
  if (device || pairing || !/^[a-f0-9]{64}$/.test(code))
    throw Error("invalid code");
  pairing = true;
  try {
    if (fs.existsSync(join(dir(), "netward.conf")))
      throw Error("local file exists");
    if (!(await safeStorage.isAsyncEncryptionAvailable()))
      throw Error("no encryption");
    const c = await request("pair", code);
    const d = { token: c.token, revision: 0, hash: "", paused: false };
    await writePrivate("device", d);
    device = d;
    await sync();
  } finally {
    pairing = false;
  }
});
local("pause", async (flag) => {
  if (!device || synchronizing) return;
  device.paused = !!flag;
  await writePrivate("device", device);
  if (flag) status = "已暫停";
  else await sync();
});
function create() {
  main = new BrowserWindow({
    width: 1260,
    height: 860,
    minWidth: 850,
    minHeight: 580,
    title: "Netward",
    ...(fs.existsSync(appIcon) ? { icon: appIcon } : {}),
    webPreferences: {
      preload: join(__dirname, "preload.cjs"),
      sandbox: true,
      nodeIntegration: false,
      contextIsolation: true,
    },
  });
  main.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
  main.webContents.on("will-navigate", (e) => e.preventDefault());
  main.webContents.on("will-prevent-unload", (e) => {
    if (
      dialog.showMessageBoxSync(main, {
        message: "放棄尚未儲存的草稿？",
        buttons: ["取消", "放棄"],
        cancelId: 0,
      }) === 1
    )
      e.preventDefault();
  });
  main.loadFile(index);
}
if (!app.requestSingleInstanceLock()) app.quit();
else {
  app.on("second-instance", () => main?.focus());
  app.whenReady().then(async () => {
    vault = app.getPath("userData");
    session.defaultSession.setPermissionRequestHandler((_, __, cb) =>
      cb(false),
    );
    session.defaultSession.webRequest.onHeadersReceived((d, cb) =>
      cb({
        responseHeaders: {
          ...d.responseHeaders,
          "Content-Security-Policy": [
            "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'",
          ],
        },
      }),
    );
    const path = join(vault, "initial-draft.json");
    if (fs.existsSync(path) && !fs.existsSync(join(vault, "history"))) {
      seed = JSON.parse(fs.readFileSync(path, "utf8"));
      fs.unlinkSync(path);
    }
    try {
      device = await readPrivate("device", null);
    } catch {
      status = "無法開啟裝置憑證";
    }
    if (device?.paused) status = "已暫停";
    try {
      if (
        !app.isPackaged &&
        process.platform === "darwin" &&
        app.dock?.setIcon &&
        fs.existsSync(appIcon)
      ) {
        app.dock.setIcon(appIcon);
      }
    } catch {}
    create();
    void sync();
    setInterval(sync, 60000);
  });
  app.on("window-all-closed", () => app.quit());
}
