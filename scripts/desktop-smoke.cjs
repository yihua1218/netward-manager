const { _electron } = require("playwright");
const path = require("node:path");
const fs = require("node:fs");
const assert = require("node:assert/strict");
(async () => {
  const user = fs.mkdtempSync(
    path.join(require("node:os").tmpdir(), "netward-ui-"),
  );
  const rows = [22, 22, 8022].map((port, i) => ({
    alias: "station",
    host: "192.0.2.10",
    user: "operator",
    line: i + 1,
    source: "test",
    port,
    jump: null,
    identity: null,
    archived: false,
    fallback: null,
  }));
  fs.writeFileSync(path.join(user, "initial-draft.json"), JSON.stringify(rows));
  const app = await _electron.launch({
    executablePath: path.resolve(process.argv[2]),
    args: ["--user-data-dir=" + user],
    timeout: 16000,
  });
  try {
    const p = await app.firstWindow();
    p.setDefaultTimeout(7500);
    p.on("pageerror", (e) => console.error(e.message));
    await p.getByText("AI 自動整理", { exact: true }).waitFor();
    assert.equal(await p.locator("tbody tr.ant-table-row").count(), 3);
    await p.getByText("AI 自動整理", { exact: true }).click();
    await p.getByText("本機合併，優先第一筆").click();
    await p.getByText("station-alt2").waitFor();
    assert.equal(await p.locator("tbody tr.ant-table-row").count(), 2);
    await p.getByText("還原合併前工作區").click();
    await p.getByText("AI 自動整理", { exact: true }).click();
    await app.evaluate(({ safeStorage }) => {
      // Only synthetic device data; never prompt the workstation keychain.
      safeStorage.isAsyncEncryptionAvailable = async () => true;
      safeStorage.encryptStringAsync = async (text) => Buffer.from(text);
      safeStorage.decryptStringAsync = async (bytes) => ({
        result: bytes.toString(),
      });
      globalThis.calls = [];
      globalThis.fetch = async (url, opts) => {
        globalThis.calls.push({ url, opts });
        return new Response(
          JSON.stringify(
            url.endsWith("/ai-pair")
              ? { id: "demo-id", token: "b".repeat(64) }
              : { picks: [2] },
          ),
        );
      };
    });
    await p.getByPlaceholder("一次性 AI 配對碼").fill("a".repeat(64));
    await p.getByText("配對 AI", { exact: true }).click();
    await p.getByText(/AI 裝置 demo-id/).waitFor();
    await p.getByText("AI 選擇並合併").click();
    await p.getByText("station-alt2").waitFor();
    const calls = await app.evaluate(() => globalThis.calls);
    assert.deepEqual(
      calls.map((c) => c.url),
      ["ai-pair", "ai-merge"].map(
        (a) => "https://netward.yihua.app/api/device/" + a,
      ),
    );
    assert.equal(
      calls[1].opts.headers.Authorization,
      "Bearer " + "b".repeat(64),
    );
    for (const v of [
      "station",
      "operator",
      "192.0.2.10",
      "8022",
      "model",
      "key",
    ])
      assert(!calls[1].opts.body.includes(v));
    assert.match(
      await p.locator("tbody tr.ant-table-row").last().innerText(),
      /8022/,
    );
    console.log("PASS desktop, draft, merge, undo and mocked API");
  } finally {
    // Chromium can still flush profile files after the debugger disconnects.
    const child = app.process();
    const stopped =
      child.exitCode === null && child.signalCode === null
        ? require("node:events").once(child, "exit")
        : Promise.resolve();
    await app.evaluate(({ app }) => app.exit(0)).catch(() => {});
    await stopped;
    fs.rmSync(user, { recursive: true, force: true, maxRetries: 4 });
  }
})().catch((e) => {
  console.error(e.message.slice(0, 800));
  process.exitCode = 1;
});
