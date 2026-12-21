const { chromium } = require("playwright");
const assert = require("node:assert/strict");
(async () => {
  const browser = await chromium.launch({ channel: "chrome", headless: true });
  try {
    const page = await browser.newPage({
      viewport: { width: 1450, height: 1050 },
    });
    page.setDefaultTimeout(6500);
    const origin = process.argv[2];
    await page.route("**/*", (r) =>
      r
        .request()
        .url()
        .startsWith(origin + "/")
        ? r.continue()
        : r.abort(),
    );
    const link = require("node:fs").readFileSync(0, "utf8").trim();
    const ready = page.waitForResponse(
      (r) => r.url() === origin + "/api/auth/verify",
    );
    await page.goto(link);
    assert.equal((await ready).status(), 200);
    await page.goto(origin + "/center");
    if (process.argv[3] === "verify") {
      await page.getByText("已發布 v2").waitFor();
      await page.getByText("草稿 v3").waitFor();
      await page.getByText(/192.0.2.9 · port 2222/).waitFor();
      await page.getByText(/alpha ·/).waitFor();
      await page.getByText(/beta ·/).waitFor();
      await page.evaluate(() => window.scrollTo(0, 0));
      if (process.env.NETWARD_CENTER_SCREENSHOT)
        await page.screenshot({
          path: process.env.NETWARD_CENTER_SCREENSHOT,
          fullPage: true,
        });

      return;
    }
    const click = async (name) => {
      console.error(name);
      await page
        .getByRole("button", {
          name: new RegExp("^" + name.split("").join("\\s*") + "$"),
        })
        .first()
        .click();
    };
    await click("匯入設定");
    await page
      .locator("textarea")
      .first()
      .fill(
        "Host station\n HostName 192.0.2.1\nHost station\n HostName 192.0.2.2",
      );
    await click("加入 2 筆候選設定");
    await page.getByText("同名衝突", { exact: true }).first().waitFor();
    await page.route(origin + "/api/ai", (r) =>
      r.fulfill({ json: { model: "test-model", clients: [] } }),
    );
    await page.route(origin + "/api/ai/merge", (r) => {
      const body = r.request().postData();
      for (const raw of ["station", "192.0.2", "test-model", "key"])
        assert(!body.includes(raw));
      return r.fulfill({ json: { picks: [1] } });
    });
    await click("AI 自動整理");
    await page.getByText(/後端模型 · test-model/).waitFor();
    await click("AI 選擇並合併");
    await page.getByText("station-alt2", { exact: true }).waitFor();
    await click("還原合併前工作區");
    const search = page.getByPlaceholder("找別名、IP、帳號、來源或跳板");
    await search.fill("192.0.2.1");
    assert.equal(await page.locator("tbody tr.ant-table-row").count(), 1);
    await click("封存");
    await click("確認封存");
    await search.fill("");
    await click("編輯");
    await page.getByLabel("HostName").fill("192.0.2.9");
    await click("保留修改");
    await click("儲存草稿");
    await page.getByText("草稿 v1").waitFor();
    await click("比較並發布");
    await page
      .getByText(/\+.*HostName 192.0.2.9/)
      .first()
      .waitFor();
    await click("確認發布");
    await page.getByText("已發布 v2").waitFor();
    await page.getByText("下載發布版").waitFor();
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e.message.split("Call log")[0]);
  process.exitCode = 1;
});
