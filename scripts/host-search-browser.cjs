const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { chromium, _electron } = require("playwright");
const fixtures = require("./host-search-fixtures.json");

const mode = process.argv[2];
const desktop = mode === "desktop";
const origin = process.argv[3];
const output = process.env.NETWARD_HOST_SEARCH_OUTPUT;
const exact = (label) => new RegExp("^" + label.split("").join("\\s*") + "$");

async function searchFlow(page, capture) {
  page.setDefaultTimeout(8000);
  const trigger = page.getByRole("button", { name: /搜尋 Host/ });
  await trigger.waitFor();
  await page.keyboard.press("Control+k");
  const search = page.getByRole("dialog", { name: "搜尋 Host", exact: true });
  const query = search.getByRole("combobox", { name: "搜尋條件" });
  const results = search.getByRole("option");
  const button = (parent, label) =>
    parent.getByRole("button", { name: exact(label) });
  const dialog = (name) => page.getByRole("dialog", { name, exact: true });
  const assertFocus = async () => {
    await page.waitForFunction(
      () => document.activeElement?.getAttribute("aria-label") === "搜尋條件",
    );
  };
  await assertFocus();
  for (const value of ["studio builder", "2001:db8::20", "builder", "ipv6"]) {
    await query.fill(value);
    await results.filter({ hasText: "[2001:db8::20]:2200" }).waitFor();
    assert.equal(await results.count(), 1, value);
    await assertFocus();
  }
  await query.fill("station");
  assert.equal(await results.count(), desktop ? 3 : 2);
  await capture("results");
  await query.press("Escape");
  await search.waitFor({ state: "hidden" });
  await trigger.evaluate((element) => {
    if (element !== document.activeElement)
      throw new Error("Escape did not restore trigger focus");
  });
  if (!desktop)
    await page.getByRole("menuitem", { name: /Inventory|資產清單/i }).click();
  await page.keyboard.press("Meta+k");
  await assertFocus();
  assert.equal(await query.inputValue(), "station");

  await query.fill("archive-me");
  await query.press("Enter");
  const editor = dialog(desktop ? "編輯 SSH 主機" : "編輯 SSH Host");
  await editor
    .getByRole(desktop ? "spinbutton" : "textbox", {
      name: desktop ? "Port" : "連接埠",
      exact: true,
    })
    .fill("2022");
  await button(editor, desktop ? "保留修改" : "儲存修改").click();
  await editor.waitFor({ state: "hidden" });
  await results.filter({ hasText: "198.51.100.4:2022" }).waitFor();
  await assertFocus();
  assert.equal(await query.inputValue(), "archive-me");

  await query.fill("reader 2022");
  await button(search, "封存").click();
  const archive = dialog("封存 Host");
  await archive.getByText("198.51.100.4:2022").waitFor();
  await button(archive, "取消").click();
  await archive.waitFor({ state: "hidden" });
  assert.equal(await results.count(), 1);
  await assertFocus();
  await button(search, "封存").click();
  await button(archive, "確認封存").click();
  await archive.waitFor({ state: "hidden" });
  await search.getByText("沒有符合的 Host").waitFor();
  await button(search, "已封存").click();
  await results.filter({ hasText: "198.51.100.4:2022" }).waitFor();
  await button(search, "還原").click();
  const restore = dialog("還原 Host");
  await button(restore, "確認還原").click();
  await restore.waitFor({ state: "hidden" });
  await search.getByText("沒有符合的 Host").waitFor();
  await button(search, "使用中").click();
  await results.filter({ hasText: "198.51.100.4:2022" }).waitFor();
  assert.equal(await query.inputValue(), "reader 2022");

  await query.fill("station");
  for (let i = 0; i < (desktop ? 3 : 2); i++) {
    await query.press("Shift+Enter");
    if (i + 1 < (desktop ? 3 : 2)) await query.press("ArrowDown");
  }
  assert.equal(
    await results.and(page.locator('[aria-selected="true"]')).count(),
    desktop ? 3 : 2,
  );
  await button(search, "合併預覽").click();
  const merge = dialog("合併 SSH Host 預覽");
  await merge.getByText("[2001:db8::20]:2200").waitFor();
  await merge.getByText("192.0.2.10:22").first().waitFor();
  if (desktop) {
    await merge.getByText(/保留為 station-alt2/).waitFor();
    await merge.getByText(/封存重複設定/).waitFor();
  }
  await capture("merge");
  await page.keyboard.press("Escape");
  await merge.waitFor({ state: "hidden" });
  assert.equal(await results.count(), desktop ? 3 : 2);
  await assertFocus();
  await button(search, "合併預覽").click();
  await button(merge, "確認合併").click();
  await merge.waitFor({ state: "hidden" });
  assert.equal(await query.inputValue(), "station");
  await assertFocus();
  assert.equal(await results.count(), desktop ? 2 : 1);
  if (desktop) {
    await results.filter({ hasText: "station-alt2" }).waitFor();
    await query.press("Escape");
    await search.waitFor({ state: "hidden" });
    await button(page, "儲存草稿").click();
    await page.getByText("本機草稿 · 不會自動上傳").waitFor();
    await page.getByText("草稿 v1", { exact: true }).waitFor();
    await page.reload();
    await trigger.waitFor();
    await trigger.click();
    await query.fill("studio builder");
    await results.filter({ hasText: "station-alt2" }).waitFor();
  }
}

async function run() {
  const profile = desktop
    ? fs.mkdtempSync(path.join(os.tmpdir(), "netward-host-search-"))
    : undefined;
  let browser;
  let electron;
  let passed = false;
  try {
    let page;
    const forbidden = [];
    if (desktop) {
      fs.writeFileSync(
        path.join(profile, "initial-draft.json"),
        JSON.stringify(fixtures),
      );
      electron = await _electron.launch({
        executablePath: require("../desktop/node_modules/electron"),
        args: [path.resolve("desktop"), `--user-data-dir=${profile}`],
      });
      page = await electron.firstWindow();
      await electron.evaluate(({ safeStorage }) => {
        safeStorage.isAsyncEncryptionAvailable = async () => true;
        safeStorage.encryptStringAsync = async (text) => Buffer.from(text);
        safeStorage.decryptStringAsync = async (bytes) => ({
          result: bytes.toString(),
        });
        globalThis.fixtureNetworkCalls = [];
        globalThis.fetch = async (url) => {
          globalThis.fixtureNetworkCalls.push(String(url));
          throw Error("fixture blocks external requests");
        };
      });
      page.on("request", (request) => {
        if (/^https?:/.test(request.url())) forbidden.push(request.url());
      });
    } else {
      browser = await chromium.launch({ channel: "chrome", headless: true });
      page = await browser.newPage({ viewport: { width: 1440, height: 960 } });
      await page.route("**/*", (route) => {
        const request = route.request();
        const url = new URL(request.url());
        const mutation =
          /^(?:POST \/api\/(?:auth\/verify|ssh-hosts\/(?:archive|merge))|PUT \/api\/ssh-hosts\/entry)$/.test(
            `${request.method()} ${url.pathname}`,
          );
        if (
          url.origin === origin &&
          !/probe|import-reachable/.test(url.pathname) &&
          (request.method() === "GET" || mutation)
        )
          return route.continue();
        forbidden.push(`${request.method()} ${url.pathname}`);
        return route.abort();
      });
      await Promise.all([
        page.waitForResponse(
          (response) => response.url() === origin + "/api/me",
        ),
        page.goto(origin + "/dashboard"),
      ]);
      assert.equal(
        await page.getByRole("button", { name: /搜尋 Host/ }).count(),
        0,
      );
      await page.goto(origin + "/__host-search-demo");
      await page.waitForURL(origin + "/dashboard");
      await page.getByRole("heading", { name: "網境管家", exact: true }).waitFor();
      const session = await page.request.get(origin + "/api/me");
      assert.equal(session.status(), 200);
      assert.equal((await session.json()).email, "one@example.invalid");
      console.log("PASS web: browser redeemed a fixture login link, opened Dashboard, and verified the Netward server session");
    }
    if (desktop) {
      await page.getByRole("button", { name: "裝置同步", exact: true }).click();
      const pairing = page.getByRole("dialog", { name: "從正式站接收設定", exact: true });
      await pairing.getByText("尚未配對", { exact: true }).waitFor();
      await pairing.getByText(/到網站取得一次性配對碼/).waitFor();
      assert.equal(await pairing.getByRole("button", { name: "配對並接收設定" }).isDisabled(), true);
      await pairing.getByRole("button", { name: "稍後再說" }).click();
      await pairing.waitFor({ state: "hidden" });
      console.log("PASS desktop: integrated first-use sync guidance can be skipped without pairing");
    }
    await searchFlow(page, async (step) => {
      if (!output) return;
      fs.mkdirSync(output, { recursive: true });
      await page.screenshot({
        path: path.join(output, `${mode}-${step}.png`),
        animations: "disabled",
      });
    });
    if (electron)
      assert.deepEqual(
        await electron.evaluate(() => globalThis.fixtureNetworkCalls),
        [],
      );
    assert.deepEqual(forbidden, []);
    passed = true;
    console.log(
      `PASS ${mode}: search fields, endpoints, Cmd/Ctrl+K, arrows, multi-select, Escape, focus, edit, archive/restore, merge preview, no external or probe requests`,
    );
  } finally {
    await browser?.close();
    if (electron) {
      const child = electron.process();
      const stopped =
        child.exitCode === null && child.signalCode === null
          ? new Promise((resolve) => child.once("exit", resolve))
          : Promise.resolve();
      // A failing draft flow can leave an unsaved-changes prompt on quit.
      // Stop only the disposable fixture process before removing its profile.
      if (passed) await electron.close();
      else child.kill("SIGKILL");
      await stopped;
    }
    if (profile)
      fs.rmSync(profile, { recursive: true, force: true, maxRetries: 3 });
  }
}

run().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
