// Build frontend/dist first and run with Playwright and Chrome installed.
const assert = require('node:assert/strict');
const { readFile } = require('node:fs/promises');
const { createServer } = require('node:http');
const path = require('node:path');
const { chromium } = require('playwright');
const account = {
  id: 'synthetic-user', email: 'dashboard@netward.invalid',
  role: 'user', display_name: null, preferred_language: 'en',
};
const inventory = {
  hosts: [{ name: 'synthetic-private-host', host_name: 'synthetic-private-host' }],
  routers: [], networks: [], identities: [], vpn_profiles: [], trust_relationships: [],
};

function deferred() {
  let release;
  const wait = new Promise((resolve) => { release = resolve; });
  return { wait, release };
}

async function run() {
  const firstCheck = deferred();
  let session = 'pending';
  let summary = 'fail';
  let options = 'fail';
  let privateRequests = 0;
  let returnCookieRead = false;
  let lateSummary = null;
  let magicRequests = 0;

  const server = createServer(async (request, response) => {
    const respond = (status, body, type = 'application/json') => {
      response.writeHead(status, { 'content-type': type, 'cache-control': 'no-store' });
      response.end(type === 'application/json' ? JSON.stringify(body) : body);
    };
    const json = (body) => respond(200, body);
    const redirect = (location, headers = {}) => {
      response.writeHead(303, { location, ...headers });
      response.end();
    };
    try {
      const { pathname } = new URL(request.url, origin);
      switch (pathname) {
        case '/api/me':
          if (session === 'pending') await firstCheck.wait;
          if (session === 'server-error') return respond(500, { error: 'fixture' });
          if (session === 'offline') return response.destroy();
          if (session === 'html') return respond(200, '<html>gateway</html>', 'text/html');
          if (session === 'cookie') {
            returnCookieRead = (request.headers.cookie || '').includes('netward_session=synthetic-session');
            return json(returnCookieRead ? account : null);
          }
          return json(session === 'valid' ? account : null);
        case '/api/auth/options':
          return options === 'fail' ? respond(503, {}) : json({ sso: options === 'sso' });
        case '/api/auth/start':
          return redirect(issuer + '/authorize');
        case '/authorize':
          return redirect(new URL('/api/auth/callback', origin).href);
        case '/api/auth/callback':
          session = 'cookie';
          return redirect('/center', {
            'set-cookie': 'netward_session=synthetic-session; Path=/api; HttpOnly; SameSite=Strict',
          });
        case '/api/auth/logout':
          session = 'guest';
          response.setHeader('set-cookie', 'netward_session=; Path=/api; HttpOnly; SameSite=Strict; Max-Age=0');
          return json({});
        case '/api/auth/verify': {
          const chunks = [];
          for await (const chunk of request) chunks.push(chunk);
          assert.deepEqual(JSON.parse(Buffer.concat(chunks)), { token: 'synthetic-link' });
          magicRequests++;
          session = 'valid';
          return json(account);
        }
      }
      if (pathname.startsWith('/api/')) privateRequests++;
      switch (pathname) {
        case '/api/summary':
          if (lateSummary) {
            await lateSummary.wait;
            return json({ hosts: 12345 });
          }
          return summary === 'fail'
            ? respond(503, {})
            : json({ routers: 0, hosts: 1, network_status: 'unknown', validation: { issues: [] } });
        case '/api/inventory': return json(inventory);
        case '/api/networks': return json({ networks: [], routes: [], vpns: [], router_clients: [], router_topology: [] });
        case '/api/config/preview': return json({});
        case '/api/problem-reports':
          return json({ reports: [{ id: 'test-report', subject: 'synthetic-private-report', status: 'open' }] });
        case '/api/center': return respond(503, {});
      }

      const dist = path.resolve(__dirname, '../frontend/dist');
      if (['/dashboard', '/center', '/login'].includes(pathname)) {
        return respond(200, await readFile(path.join(dist, 'index.html')), 'text/html');
      }
      if (/^\/assets\/[\w.-]+\.(?:css|js)$/.test(pathname)) {
        const type = pathname.endsWith('.css') ? 'text/css' : 'text/javascript';
        return respond(200, await readFile(path.join(dist, pathname)), type);
      }
      return respond(404, {});
    } catch (error) {
      console.error(error);
      return respond(500, {});
    }
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const origin = new URL('http://127.0.0.1:' + port);
  const issuer = 'http://localhost:' + port;
  let browser;
  try {
    browser = await chromium.launch({ channel: 'chrome', headless: true });
    const page = await browser.newPage({ viewport: { width: 1450, height: 1050 } });
    page.setDefaultTimeout(8000);
    await page.addInitScript(() => localStorage.setItem('i18n_lang', 'en'));
    await page.route('**/*', (route) => {
      const { origin: target } = new URL(route.request().url());
      return target === origin.origin || target === issuer ? route.continue() : route.abort();
    });

    const visible = (value) => page.getByText(value, { exact: true }).waitFor({ state: 'visible' });
    const absent = async (value) => assert.equal(await page.getByText(value, { exact: true }).count(), 0);
    const login = page.getByRole('link', { name: 'Continue with Yihua' });
    const retry = page.getByRole('button', { name: 'Retry', exact: true });
    const refresh = page.getByRole('button', { name: 'Refresh', exact: true });
    const dashboard = page.getByRole('heading', { name: '網境管家' });
    const privateAlert = 'Could not check your Netward session.';

    await page.goto(new URL('/dashboard', origin).href);
    await visible('Checking your Netward session…');
    assert.equal(await login.count(), 0);
    assert.equal(await dashboard.count(), 0);
    session = 'server-error';
    firstCheck.release();
    await visible(privateAlert);
    for (const failure of ['offline', 'html']) {
      session = failure;
      const check = page.waitForRequest('**/api/me');
      await retry.click();
      await check;
      await visible(privateAlert);
      assert.equal(await login.count(), 0);
    }
    assert.equal(privateRequests, 0);
    session = 'valid';
    await retry.click();
    await dashboard.waitFor();
    await visible(account.email);
    await visible('Could not load the Dashboard summary. Refresh to try again.');
    await visible('Validation results unavailable');
    await absent('No blocking validation errors');
    assert.ok((await page.locator('.metric-row .ant-statistic-content-value').allTextContents()).every((value) => value === '—'));
    await visible('synthetic-private-host');
    await visible('synthetic-private-report');

    summary = 'success';
    await refresh.click();
    await visible('No blocking validation errors');
    const metric = (title) => page.locator('.ant-statistic').filter({ has: page.getByText(title, { exact: true }) })
      .locator('.ant-statistic-content-value').textContent();
    assert.equal(await metric('Routers'), '0');
    assert.equal(await metric('Networks'), '—');

    lateSummary = deferred();
    const lateRequest = page.waitForResponse((response) => response.url().endsWith('/api/summary'));
    const completeLateSummary = page.waitForRequest('**/api/summary');
    await refresh.click();
    await completeLateSummary;
    await page.getByRole('button', { name: 'Logout', exact: true }).click();
    await visible('No active Netward session');
    await visible('Could not load sign-in options.');
    lateSummary.release();
    await lateRequest;
    await absent(account.email);
    await absent('synthetic-private-host');
    await absent('synthetic-private-report');
    await absent('12345');
    assert.equal(await dashboard.count(), 0);

    lateSummary = null;
    options = 'sso';
    await retry.click();
    assert.equal(await login.getAttribute('href'), '/api/auth/start');
    await login.click();
    await page.waitForURL('**/center');
    await visible(account.email);
    assert.equal(returnCookieRead, true);
    await page.getByRole('menuitem', { name: 'Dashboard' }).click();
    await page.waitForURL('**/dashboard');
    await dashboard.waitFor();
    await visible('synthetic-private-host');

    options = 'email';
    await page.getByRole('button', { name: 'Logout', exact: true }).click();
    await page.getByRole('textbox', { name: 'Email' }).waitFor();
    assert.equal(await login.count(), 0);
    await page.goto(new URL('/login#token=synthetic-link', origin).href);
    await page.waitForURL('**/dashboard');
    await dashboard.waitFor();
    await visible(account.email);
    assert.equal(magicRequests, 1);

    console.log('PASS: checking, lookup failures and retry, signed-in data, unknown vs zero, logout and delayed data, sign-in options, synthetic callback and magic-link return');
  } finally {
    firstCheck.release();
    lateSummary?.release();
    await browser?.close();
    server.close();
    server.closeAllConnections();
  }
}

run().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
