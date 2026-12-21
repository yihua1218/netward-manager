const { contextBridge, ipcRenderer } = require("electron");
contextBridge.exposeInMainWorld("netward", {
  ai: (action, value) => ipcRenderer.invoke("ai", action, value),
  read: (revision) => ipcRenderer.invoke("read", revision),
  save: (base, entries) => ipcRenderer.invoke("save", base, entries),
  online: () => ipcRenderer.invoke("online"),
  pair: (code) => ipcRenderer.invoke("pair", code),
  status: () => ipcRenderer.invoke("status"),
  pause: (enabled) => ipcRenderer.invoke("pause", enabled),
});
