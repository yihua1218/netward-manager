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
    await p.getByPlaceholder("只用於這次請求，關閉即清除").fill("synthetic");
    let called = false;
    await p.route(
      "https://api.openai.com/v1/chat/completions",
      async (route) => {
        const req = route.request();
        if (req.method() === "POST") {
          called = true;
          for (const v of [
            "192.0.2.10",
            "operator",
            "station",
            "synthetic",
            "8022",
          ])
            assert(!req.postData().includes(v));
        }
        await route.fulfill({
          status: 200,
          headers: {
            "Access-Control-Allow-Origin": "*",
            "Access-Control-Allow-Headers": "*",
          },
          json: { choices: [{ message: { content: '{"picks":[2]}' } }] },
        });
      },
    );
    await p.getByText("AI 選擇並合併").click();
    await p.getByText("station-alt2").waitFor();
    assert(called);
    assert.match(
      await p.locator("tbody tr.ant-table-row").last().innerText(),
      /8022/,
    );
    console.log("PASS desktop, draft, merge, undo and mocked API");
  } finally {
    await app.evaluate(({ app }) => app.exit(0)).catch(() => {});
    fs.rmSync(user, { recursive: true, force: true });
  }
})().catch((e) => {
  console.error(e.message.slice(0, 800));
  process.exitCode = 1;
});
