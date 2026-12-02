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
  await page.getByLabel('Engine', { exact: true }).selectOption('cli');
  await page.getByLabel('Model', { exact: true }).selectOption('claude-opus-5-5');
  await page.getByLabel('Reasoning', { exact: true }).selectOption('medium');
  await page.getByLabel('Model', { exact: true }).selectOption('claude-opus-4-6');
  assert.equal(await page.getByLabel('Reasoning', { exact: true }).inputValue(), '');
  assert.equal(await page.locator('#effort option[value="xhigh"]').count(), 0);
  await page.getByLabel('Engine', { exact: true }).selectOption('demo');
  const input = page.getByLabel('Message for this session');
  await input.fill('Xin chào, kiểm tra phê duyệt 🧪');
  await page.getByRole('button', { name: 'Send ↑', exact: true }).click();
  await page.getByRole('button', { name: 'Deny', exact: true }).click();
  await page.getByText('Turn complete', { exact: true }).waitFor();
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
  await page.getByLabel('Engine', { exact: true }).selectOption('demo');
  await page.screenshot({ path: process.env.AGENT_DESK_SCREENSHOT || '/tmp/agent-desk-desktop.png', fullPage: true });
  await page.setViewportSize({ width: 390, height: 844 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
  await page.screenshot({ path: '/tmp/agent-desk-mobile.png', fullPage: true });
  assert.deepEqual(errors, []);
  console.log('Browser workflow passed: project, task, demo permission, review, persisted draft, responsive layout.');
} finally {
  await browser?.close();
  server.kill('SIGTERM');
  await new Promise(resolve => server.once('exit', resolve));
  await rm(data, { recursive: true, force: true });
  await rm(project, { recursive: true, force: true });
}
