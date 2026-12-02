import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || 'playwright');
const root = resolve(import.meta.dirname, '..');
const data = await mkdtemp(join(tmpdir(), 'agent-desk-browser-'));
const project = await mkdtemp(join(tmpdir(), 'agent-desk-project-'));
const server = spawn(join(root, 'target/debug/agent-desk'), [], {
  env: { ...process.env, AGENT_DESK_DATA: data, AGENT_DESK_PORT: '0' }, stdio: ['ignore', 'pipe', 'inherit'],
});
let browser;
try {
  const lines = createInterface({ input: server.stdout });
  const url = await Promise.race([
    new Promise((resolve, reject) => {
      lines.on('line', line => { if (line.startsWith('AGENT_DESK_URL=')) resolve(line.slice(15)); });
      server.on('exit', code => reject(new Error('Server exited: ' + code)));
    }),
    new Promise((_, reject) => setTimeout(() => reject(new Error('Startup timeout')), 10000).unref()),
  ]);
  browser = await chromium.launch({ executablePath: process.env.CHROME_PATH || '/usr/bin/google-chrome', headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write'], { origin: new URL(url).origin });
  await page.route('**/api/sessions/*/events?after=*', async (route) => {
    const response = await route.fetch();
    const events = await response.json();
    for (const event of events) {
      if (event.kind === 'text' && event.payload.text?.includes('Demo inspection denied')) {
        event.payload.text += '\n\n## Example output\n\n- First step\n- Second step\n\n```js\nconst answer = 42;\n```';
      }
    }
    await route.fulfill({ response, json: events });
  });
  await page.goto(url);
  await page.getByRole('button', { name: 'Settings', exact: true }).waitFor();
  if (await page.getByRole('dialog').isVisible()) {
    await page.getByRole('button', { name: 'Done', exact: true }).click();
  }
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByLabel('Workspace theme').selectOption('warm-light');
  assert.equal(await page.locator('html').getAttribute('data-theme'), 'warm-light');
  await page.getByRole('button', { name: 'Done', exact: true }).click();
  await page.getByRole('button', { name: 'Add your first project' }).click();
  await page.getByLabel('Project path').fill(project);
  await page.getByRole('dialog').getByRole('button', { name: 'Add project', exact: true }).click();
  await page.getByRole('button', { name: '+ New task', exact: true }).click();
  await page.getByLabel('Task title').fill('Verify local workflow');
  await page.getByRole('button', { name: 'Create task', exact: true }).click();
  const config = page.locator('summary[aria-label="Configure agent, model and reasoning"]');
  assert.equal(await page.getByLabel('Engine', { exact: true }).count(), 0);
  await config.click();
  await page.getByLabel('Engine', { exact: true }).selectOption('cli');
  await page.getByLabel('Model', { exact: true }).selectOption('claude-opus-5-5');
  await page.getByLabel('Reasoning', { exact: true }).selectOption('medium');
  await page.getByLabel('Model', { exact: true }).selectOption('claude-opus-4-6');
  assert.equal(await page.getByLabel('Reasoning', { exact: true }).inputValue(), '');
  assert.equal(await page.locator('#effort option[value="xhigh"]').count(), 0);
  assert.match(await config.innerText(), /Opus 4\.6/);
  const quota = page.locator('.quota summary');
  await quota.click();
  await page.getByText('No quota reported for this session.', { exact: false }).waitFor();
  await quota.click();
  await page.route('**/api/codex/quota', (route) => route.fulfill({ json: [{ label: '5-hour window', remaining: 76, resets_at: null }] }));
  await config.click();
  await page.getByLabel('Engine', { exact: true }).selectOption('codex');
  await quota.click();
  await page.locator('.quota summary[aria-label^="Quota: 76%"]').waitFor();
  await page.getByText('5-hour window', { exact: true }).waitFor();
  await quota.click();
  await page.locator('.quota:not([open])').waitFor();
  await config.click();
  await page.getByLabel('Engine', { exact: true }).selectOption('demo');
  await page.keyboard.press('Escape');
  const input = page.getByLabel('Message for this session');
  await input.fill('Xin chào, kiểm tra phê duyệt 🧪');
  await page.getByRole('button', { name: 'Send ↑', exact: true }).click();
  await page.getByRole('button', { name: 'Deny', exact: true }).click();
  await page.getByText('Turn complete', { exact: true }).waitFor();
  await page.getByRole('heading', { name: 'Example output' }).waitFor();
  const userMessage = await page.locator('.message.user').boundingBox();
  const agentMessage = await page.locator('.message:not(.user)').first().boundingBox();
  assert.ok(userMessage && agentMessage && userMessage.x > agentMessage.x, 'User messages should sit to the right of agent replies');
  await page.getByRole('button', { name: 'Copy code block 1' }).click();
  await page.getByText('Code copied to the clipboard.', { exact: true }).waitFor();
  assert.equal(await page.evaluate(() => navigator.clipboard.readText()), 'const answer = 42;\n');
  await page.getByRole('button', { name: 'Review changes', exact: true }).click();
  await page.getByRole('heading', { name: 'Working tree' }).waitFor();
  await input.fill('Bản nháp được giữ lại');
  await page.waitForTimeout(900);
  await page.reload();
  await page.getByRole('button', { name: 'Settings', exact: true }).waitFor();
  assert.equal(await page.locator('html').getAttribute('data-theme'), 'warm-light');
  if (await page.getByRole('dialog').isVisible()) {
    await page.getByRole('button', { name: 'Done', exact: true }).click();
  }
  await page.getByLabel('Message for this session').waitFor();
  await page.getByText('Turn complete', { exact: true }).waitFor();
  assert.equal(await page.getByLabel('Message for this session').inputValue(), 'Bản nháp được giữ lại');
  await page.screenshot({ path: process.env.AGENT_DESK_SCREENSHOT || '/tmp/agent-desk-desktop.png', fullPage: true });
  await page.setViewportSize({ width: 390, height: 844 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
  await config.click();
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
  await page.screenshot({ path: '/tmp/agent-desk-mobile.png', fullPage: true });
  await page.keyboard.press('Escape');
  await page.setViewportSize({ width: 1440, height: 1000 });
  const manage = (label) => page.getByLabel(label, { exact: true });
  const workspaceDialog = page.getByRole('dialog');
  await manage('Manage task Verify local workflow').click();
  await page.getByRole('button', { name: 'New session', exact: true }).click();
  await page.locator('.session-link').nth(1).waitFor();
  const selectedRow = page.locator('.workspace-row').filter({ has: page.locator('.session-link.chosen') });
  await selectedRow.locator('summary').click();
  await selectedRow.getByRole('button', { name: 'Edit', exact: true }).click();
  await workspaceDialog.getByLabel('Name', { exact: true }).fill('Disposable session');
  await workspaceDialog.getByRole('button', { name: 'Save changes' }).click();
  await page.getByRole('button', { name: /^Disposable session/ }).waitFor();
  await manage('Manage session Disposable session').click();
  await selectedRow.getByRole('button', { name: 'Delete', exact: true }).click();
  await workspaceDialog.getByRole('button', { name: 'Delete session' }).click();
  await page.getByRole('button', { name: /^Disposable session/ }).waitFor({ state: 'detached' });
  await page.getByText('Turn complete', { exact: true }).waitFor();
  assert.deepEqual(errors, []);
  console.log('Browser workflow passed: chat, quota, responsive layout, create/rename/delete session and history retention.');
} finally {
  await browser?.close();
  server.kill('SIGTERM');
  await new Promise(resolve => server.once('exit', resolve));
  await rm(data, { recursive: true, force: true });
  await rm(project, { recursive: true, force: true });
}
