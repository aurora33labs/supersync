// End-to-end tour of the web app against a fresh server.
//   node e2e/tour.mjs <server-log> <base-url> [screenshot-dir]
// The server must have no accounts yet: the tour reads the setup code from its log.
import { chromium } from 'playwright';
import { AxeBuilder } from '@axe-core/playwright';
import { mkdirSync, readFileSync } from 'node:fs';
const [log, base, shots = 'e2e/shots'] = process.argv.slice(2);
const fixtures = new URL('.', import.meta.url).pathname;
mkdirSync(shots, { recursive: true });
const code = readFileSync(log, 'utf8').match(/setup code ([A-Z0-9-]+)/)[1];
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {});
const problems = [];
let ok = 0, fail = 0;
const check = (cond, label) => { cond ? ok++ : fail++; console.log(cond ? '✓' : '✗', label); };
const c = await browser.newContext({ viewport: { width: 1360, height: 860 }, locale: 'en-US' });
const p = await c.newPage();
p.on('console', (m) => { if (m.type() === 'error' && !/401|415/.test(m.text())) problems.push(m.text()); });
p.on('pageerror', (e) => problems.push(e.message));
const shot = (name) => p.screenshot({ path: `${shots}/${name}.png` });
// A failed step leaves a screenshot of where it stopped.
process.on('uncaughtException', async (e) => {
  console.error(e);
  await p.screenshot({ path: `${shots}/failure.png` }).catch(() => {});
  process.exit(1);
});
// WCAG 2.2 AA audit of the current screen; any violation fails the tour.
const audit = async (page, label) => {
  const { violations } = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']).analyze();
  for (const v of violations) console.log(`  a11y ${label}: ${v.id} (${v.nodes.length}) ${v.nodes.slice(0, 3).map((n) => n.target.join(' ')).join(' | ')}`);
  check(violations.length === 0, `a11y: ${label}`);
};

await p.goto(base);
await p.getByRole('heading', { name: 'Set up your server' }).waitFor();
await shot('01-setup');
await audit(p, 'setup');
await p.getByLabel('Setup code').fill(code.toLowerCase());
await p.getByLabel('Workspace name').fill('Estudio Demo');
await p.getByRole('button', { name: 'Continue' }).click();
await p.getByLabel('Username').fill('alice');
await p.getByLabel('Display name').fill('Alice Martín');
await p.getByLabel('New password').fill('a-long-test-password');
await p.getByLabel('Repeat the password').fill('a-long-test-password');
await shot('02-setup-admin');
await p.getByRole('button', { name: 'Create administrator' }).click();
await p.getByRole('heading', { name: /Welcome to Estudio Demo/ }).waitFor();
check(true, 'setup completes and lands on the welcome screen');
await shot('03-welcome');

await p.getByRole('button', { name: 'Create project' }).first().click();
await p.getByLabel('Name').fill('Website redesign');
check(await p.getByRole('radio', { name: /^Basic/ }).isChecked(), 'new projects start with the basic workflow selected');
await p.waitForTimeout(400);
await shot('03b-new-project');
await audit(p, 'new project dialog');
await p.getByRole('dialog').getByRole('button', { name: 'Create project' }).click();
await p.getByRole('heading', { name: 'This project is empty' }).waitFor();
check(true, 'project created, empty state shown');
await shot('04-empty-project');
await audit(p, 'empty project');

// Publish a note with tags and a file.
await p.getByRole('link', { name: 'Publish the first one' }).click();
await p.getByLabel('Title').fill('Homepage proposal');
const tags = p.locator('.tag-input input');
await tags.fill('design'); await tags.press('Enter');
await tags.fill('v1,'); 
await p.getByLabel('Text', { exact: true }).fill('# Proposal\n\n- [x] Hero\n- [ ] Footer\n\n| a | b |\n|---|---|\n| 1 | 2 |');
await p.locator('input[type=file]').setInputFiles([`${fixtures}fixture.png`, `${fixtures}fixture.pdf`]);
await p.getByText('ready').first().waitFor({ timeout: 20000 });
await shot('05-composer');
await audit(p, 'composer');
await p.getByRole('button', { name: 'Publish' }).first().click();
await p.getByRole('heading', { name: 'Homepage proposal' }).waitFor();
check(true, 'published with files');
await p.waitForTimeout(800);
await shot('06-detail');
await audit(p, 'detail');

// New version and compare.
await p.getByRole('link', { name: 'Edit' }).click();
await p.getByLabel('Text', { exact: true }).fill('# Proposal v2\n\nUpdated hero.');
await p.keyboard.press('Control+Enter');
await p.getByText('Version 2 saved').waitFor();
await p.getByRole('button', { name: 'Compare with v1' }).click({ force: true });
await p.getByRole('heading', { name: 'Changes from v1 to v2' }).waitFor();
check(true, 'compare versions');
await shot('07-compare');

// A draft left open while someone else saves a newer version must not overwrite it.
await p.getByRole('link', { name: 'Edit' }).click();
await p.getByLabel('Text', { exact: true }).fill('# Proposal\n\nStale draft.');
await p.waitForTimeout(700);
await p.evaluate(async () => {
  const id = location.pathname.split('/')[4];
  const h = { 'X-SuperSync-Web': '1', 'Content-Type': 'application/json' };
  const r = await (await fetch(`/api/v1/items/${id}`, { headers: h })).json();
  const input = { kind: r.kind, title: r.title, body: 'Saved by an agent.', tags: r.tags, upload_ids: r.attachments.map((a) => a.upload_id), base_version: r.version, origin: 'agent' };
  const res = await fetch(`/api/v1/items/${id}/revisions`, { method: 'POST', headers: { ...h, 'Idempotency-Key': crypto.randomUUID() }, body: JSON.stringify(input) });
  if (!res.ok) throw new Error(`revise failed: ${res.status}`);
});
await p.getByRole('button', { name: 'Cancel' }).click();
// Leaving with unsaved edits asks first, in the app's own dialog.
await p.getByRole('dialog', { name: 'Leave without saving?' }).getByRole('button', { name: 'Leave' }).click();
await p.getByRole('link', { name: 'Edit' }).click();
await p.getByText('Someone saved another version').waitFor();
check((await p.getByLabel('Text', { exact: true }).inputValue()).includes('Stale draft'), 'stale draft is restored and flagged as a conflict');
await p.getByRole('button', { name: 'Discard draft' }).click();
check((await p.getByLabel('Text', { exact: true }).inputValue()) === 'Saved by an agent.', 'discarding the draft shows the newest version');
await p.getByRole('button', { name: 'Cancel' }).click();

// A session that ends mid-edit asks for the password over the editor; the text survives.
await p.getByRole('link', { name: 'Edit' }).click();
await p.getByLabel('Text', { exact: true }).fill('# Proposal v3\n\nWritten while the session ended.');
await c.clearCookies();
await p.keyboard.press('Control+Enter');
await p.getByRole('dialog', { name: 'Your session ended' }).waitFor();
await p.waitForTimeout(400);
await shot('07b-session-expired');
await p.getByRole('dialog').getByLabel('Password', { exact: true }).fill('a-long-test-password');
await p.getByRole('dialog').getByRole('button', { name: 'Sign in' }).click();
await p.getByRole('dialog', { name: 'Your session ended' }).waitFor({ state: 'detached' });
check((await p.getByLabel('Text', { exact: true }).inputValue()).includes('Written while the session ended'), 'expired session keeps the editor and its text');
await p.getByRole('button', { name: 'Save new version' }).first().click();
await p.getByText('Version 4 saved').waitFor();
check(true, 'saving works again after signing back in');

// A second note so the catalog has content.
await p.getByRole('link', { name: 'Website redesign' }).first().click();
await p.keyboard.press('n');
await p.getByLabel('Title').fill('Meeting notes');
await p.getByLabel('Text', { exact: true }).fill('Decisions from Monday.');
await p.getByRole('button', { name: 'Publish' }).first().click();
await p.getByRole('heading', { name: 'Meeting notes' }).waitFor();

// Word documents render inside a frame that may not run scripts.
await p.getByRole('link', { name: 'Website redesign' }).first().click();
await p.keyboard.press('n');
await p.locator('input[type=file]').setInputFiles(`${fixtures}fixture.docx`);
await p.getByText('ready').first().waitFor({ timeout: 20000 });
await p.getByRole('button', { name: 'Publish' }).first().click();
await p.getByRole('heading', { name: 'fixture.docx' }).waitFor();
await p.frameLocator('iframe.docx-frame').getByText('Quarterly report').waitFor();
check(!(await p.locator('iframe.docx-frame').getAttribute('sandbox')).includes('allow-scripts'), 'Word preview renders in a script-free sandbox');
await shot('07c-docx');
await p.getByRole('link', { name: 'Website redesign' }).first().click();
await p.locator('.item-card').first().waitFor();
await shot('08-catalog-grid');
await p.keyboard.press('l');
await p.locator('table.item-table').waitFor();
await shot('09-catalog-list');
await audit(p, 'catalog list');
await p.locator('table input[type=checkbox]').nth(1).check();
await p.getByText('1 selected').waitFor();
await shot('10-bulk');
await p.getByRole('button', { name: 'Move to trash' }).first().click();
await p.getByText('Moved to the trash').waitFor();
await p.getByRole('button', { name: 'Undo' }).click();
await p.waitForTimeout(800);
check(await p.locator('table.item-table tbody tr').count() === 3, 'undo restores the trashed item');

// The server sorts by name across pages: A→Z puts "fixture.docx" before "Homepage proposal".
await p.getByRole('button', { name: 'Name' }).click();
await p.waitForTimeout(700);
check((await p.locator('table.item-table tbody tr .item-title').first().textContent()) === 'fixture.docx', 'list sorts by name on the server');
await p.getByRole('button', { name: 'Name' }).click();
await p.waitForTimeout(500);

// Search as you type.
await p.getByPlaceholder('Search titles, text and tags').fill('meeting');
await p.waitForTimeout(900);
check(await p.locator('table.item-table tbody tr').count() === 1, 'live search filters');
await p.getByPlaceholder('Search titles, text and tags').fill('');
await p.waitForTimeout(700);

// Command palette.
await p.keyboard.press('Control+k');
await p.getByPlaceholder('Search publications, projects and actions…').fill('home');
await p.getByRole('option', { name: /Homepage proposal/ }).waitFor();
await shot('11-palette');
await audit(p, 'palette');
await p.keyboard.press('Enter');
await p.getByRole('heading', { name: 'Homepage proposal' }).waitFor();
check(true, 'palette opens a publication');

// A tag on a publication filters the catalog by that tag.
await p.locator('.detail-side .tag', { hasText: 'design' }).click();
await p.getByRole('button', { name: 'Stop filtering by tag design' }).waitFor();
await p.waitForTimeout(500);
check(await p.locator('table.item-table tbody tr').count() === 1, 'tag filter shows only tagged publications');
await p.getByRole('button', { name: 'Stop filtering by tag design' }).click();
await p.locator('table.item-table .name-cell', { hasText: 'Homepage proposal' }).click();
await p.getByRole('heading', { name: 'Homepage proposal' }).waitFor();

// Comparing versions side by side marks changed words; `c` toggles the comparison.
await p.keyboard.press('c');
await p.locator('.diff').waitFor();
await p.getByRole('radio', { name: 'Side by side' }).click();
await p.locator('.diff-split ins').first().waitFor();
await shot('11b-compare-split');
await audit(p, 'compare side by side');
check(true, 'side-by-side comparison marks changed words');
await p.getByRole('radio', { name: 'Inline' }).click();
await p.keyboard.press('c');

// Comments on a publication.
await p.getByLabel('Add a comment').fill('Looks **good** to me.');
await p.getByRole('button', { name: 'Comment', exact: true }).click();
await p.locator('.comment-body', { hasText: 'Looks good to me.' }).waitFor();
check(true, 'comments appear under the publication');

// A public link opens without an account.
await p.getByRole('button', { name: 'More' }).first().click();
await p.getByRole('menuitem', { name: 'Share publicly…' }).click();
await p.getByRole('button', { name: 'Create link' }).click();
const publicLink = await p.locator('.copy-box input').inputValue();
await shot('11c-share-dialog');
await audit(p, 'share dialog');
await p.keyboard.press('Escape');
const anon = await browser.newContext({ viewport: { width: 1200, height: 860 }, locale: 'en-US' });
const ap = await anon.newPage();
ap.on('pageerror', (e) => problems.push('public link: ' + e.message));
await ap.goto(publicLink);
await ap.getByRole('heading', { name: 'Homepage proposal' }).waitFor();
check(await ap.getByText('Shared from Estudio Demo').count() === 1, 'public link shows the publication to a visitor');
await ap.screenshot({ path: `${shots}/11d-public-link.png` });
await audit(ap, 'public link');
await anon.close();

// Settings and admin.
await p.goto(`${base}/settings?tab=agents`);
await p.getByRole('button', { name: 'Create token' }).click();
await p.getByText(/Copy it now/).waitFor();
check((await p.locator('.copy-box textarea').inputValue()).includes('ss_pat_'), 'agent token has prefix');
await shot('12-settings-agents');
await p.getByRole('button', { name: 'Done' }).click();
await p.goto(`${base}/settings?tab=security`);
await p.getByText('This device').waitFor();
await shot('13-settings-security');
await audit(p, 'settings');
// Two-step sign-in: the setup shows a QR code and a key to type by hand.
await p.getByRole('button', { name: 'Set up' }).click();
// Setting it up asks for the password first.
await p.getByRole('dialog').getByLabel('Password', { exact: true }).fill('a-long-test-password');
await p.getByRole('dialog').getByRole('button', { name: 'Continue' }).click();
await p.locator('img.totp-qr').waitFor();
await shot('13b-two-step-setup');
await audit(p, 'two-step setup');
check(true, 'two-step setup shows a QR code');
await p.locator('.totp-setup').getByRole('button', { name: 'Cancel' }).click();
await p.goto(`${base}/admin`);
await p.getByText('Storage used').waitFor();
await shot('14-admin');
await p.goto(`${base}/admin?tab=instance`);
await shot('15-admin-instance');
await audit(p, 'admin');
await p.goto(`${base}/admin?tab=projects`);
await p.getByRole('button', { name: 'Actions for Website redesign' }).waitFor();
await audit(p, 'admin projects');
await p.goto(`${base}/admin?tab=audit`);
await p.getByRole('cell', { name: 'Signed in' }).first().waitFor();
await shot('15a-admin-audit');
await audit(p, 'admin audit');
check(true, 'audit log lists sign-ins');

// People: a second account, found by part of its name when adding members.
const invite = await p.evaluate(async () => (await fetch('/api/v1/admin/invites', { method: 'POST', headers: { 'X-SuperSync-Web': '1' } })).json());
const other = await browser.newContext();
const bruno = await (await other.request.post(`${base}/api/v1/auth/accept`, { data: { invite: invite.token, username: 'bruno', password: 'a-long-test-password', display_name: 'Bruno Díaz' } })).json();
await other.request.post(`${base}/api/v1/projects`, { headers: { Authorization: `Bearer ${bruno.token}` }, data: { name: 'Bruno sketches' } });
await other.close();
// Administrators see projects they are not in, apart from their own.
await p.goto(base);
await p.getByRole('heading', { name: 'Other projects' }).waitFor();
check(await p.locator('section[aria-labelledby=admin-projects] .project-card').count() === 1, 'admin sees other people’s projects apart');
check(await p.locator('.sidebar').getByText('Bruno sketches').count() === 0, 'they stay out of the sidebar');
await shot('15c-admin-other-projects');
await audit(p, 'projects page with admin section');
await p.goto(`${base}/admin?tab=projects`);
await p.getByRole('button', { name: 'Actions for Bruno sketches' }).click();
await p.getByRole('menuitem', { name: 'Open project' }).click();
await p.getByRole('heading', { name: 'Bruno sketches' }).waitFor();
check(true, 'admin opens a project they are not a member of');
await p.goto(`${base}/admin?tab=users`);
await p.getByRole('button', { name: 'Actions for bruno' }).click();
await p.getByRole('menuitem', { name: 'Edit name, username or email' }).click();
await p.getByRole('dialog').getByLabel('Username').fill('bruno_d');
await p.getByRole('dialog').getByRole('button', { name: 'Save' }).click();
await p.getByText('@bruno_d updated').waitFor();
check(true, 'admin renames a user');
await p.goto(`${base}/settings`);
await p.getByLabel('Username').fill('alice_m');
await p.getByRole('button', { name: 'Save', exact: true }).first().click();
await p.locator('.user-button').getByText('@alice_m').waitFor();
check(true, 'people change their own username');

// Connecting the Claude app: a registered client gets a consent screen.
const registered = await p.evaluate(async () => (await fetch('/api/v1/oauth/register', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ client_name: 'Claude', redirect_uris: ['https://claude.ai/api/mcp/auth_callback'] }) })).json());
await p.goto(`${base}/oauth/authorize?response_type=code&client_id=${registered.client_id}&redirect_uri=${encodeURIComponent('https://claude.ai/api/mcp/auth_callback')}&state=s1&code_challenge=${'a'.repeat(43)}&code_challenge_method=S256&scope=read%20write%20share`);
await p.getByRole('heading', { name: 'Connect Claude' }).waitFor();
await shot('15b-oauth-consent');
await audit(p, 'oauth consent');
check(await p.getByRole('button', { name: 'Allow' }).count() === 1, 'Claude connector consent screen');

// Dark theme on desktop.
await p.emulateMedia({ colorScheme: 'dark' });
await p.goto(base);
await p.locator('.item-card, .page-header').first().waitFor();
await p.getByRole('link', { name: 'Website redesign' }).first().click();
await p.locator('table.item-table').waitFor();
await p.waitForTimeout(400);
await shot('15b-dark-catalog');
await audit(p, 'dark catalog');
// Axe cannot run inside the Word preview's script-free frame, so audit a note with files.
await p.locator('table.item-table .name-cell', { hasText: 'Homepage proposal' }).click();
await p.locator('.detail').waitFor();
await p.waitForTimeout(600);
await shot('15c-dark-detail');
await audit(p, 'dark detail');
await p.goto(`${base}/settings`);
await p.waitForTimeout(500);
await audit(p, 'dark settings');
await p.emulateMedia({ colorScheme: 'light' });

// 200% zoom: half the width at the same font size must not scroll sideways (WCAG 1.4.10).
const z = await browser.newContext({ viewport: { width: 680, height: 430 }, locale: 'en-US', storageState: await c.storageState() });
const zp = await z.newPage();
for (const path of ['/', '/settings', '/admin']) {
  await zp.goto(base + path);
  await zp.waitForTimeout(600);
  check(!(await zp.evaluate(() => document.documentElement.scrollWidth > window.innerWidth)), `200% zoom ${path}: no overflow`);
}
await zp.screenshot({ path: `${shots}/15d-zoom-200.png` });
await z.close();

// Spanish + dark + mobile.
const m = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: 'es-ES', colorScheme: 'dark', storageState: await c.storageState() });
const mp = await m.newPage();
mp.on('pageerror', (e) => problems.push('mobile: ' + e.message));
await mp.goto(base);
await mp.locator('.project-card').first().waitFor();
await mp.screenshot({ path: `${shots}/16a-mobile-projects.png` });
await audit(mp, 'mobile projects');
await mp.locator('.project-card a').first().click();
await mp.locator('.item-card, .page-header').first().waitFor();
await mp.waitForTimeout(600);
await mp.screenshot({ path: `${shots}/16-mobile-dark-es.png` });
await audit(mp, 'mobile dark');
check(await mp.getByRole('link', { name: 'Publicar' }).count() > 0, 'Spanish UI from browser language');
check(!(await mp.evaluate(() => document.documentElement.scrollWidth > window.innerWidth)), 'mobile: no horizontal overflow');
await mp.getByRole('button', { name: 'Menú', exact: true }).click();
await mp.waitForTimeout(400);
await mp.screenshot({ path: `${shots}/17-mobile-menu.png` });
await mp.goto(`${base}/settings`);
await mp.waitForTimeout(500);
check(!(await mp.evaluate(() => document.documentElement.scrollWidth > window.innerWidth)), 'mobile settings: no overflow');
await mp.screenshot({ path: `${shots}/18-mobile-settings.png`, fullPage: true });

// Videos fit inside the preview whatever their shape, with their controls visible.
const fits = (page) =>
  page.evaluate(() => {
    const v = document.querySelector('.media-viewer video');
    const box = document.querySelector('.preview-body');
    if (!v || !box) return false;
    const a = v.getBoundingClientRect(), b = box.getBoundingClientRect();
    return v.controls && getComputedStyle(v).objectFit === 'contain' && a.height > 50 && a.top >= b.top && a.bottom <= b.bottom + 0.5 && a.left >= b.left && a.right <= b.right + 0.5;
  });
await p.goto(base);
await p.getByRole('link', { name: 'Website redesign' }).first().click();
await p.keyboard.press('n');
await p.getByLabel('Title').fill('Video clips');
await p.locator('input[type=file]').setInputFiles([`${fixtures}fixture-wide.webm`, `${fixtures}fixture-tall.webm`]);
await p.getByText('ready').nth(1).waitFor({ timeout: 20000 });
await p.getByRole('button', { name: 'Publish' }).first().click();
await p.getByRole('heading', { name: 'Video clips' }).waitFor();
await p.locator('.media-viewer video').waitFor();
await p.waitForTimeout(600);
check(await fits(p), 'wide video fits the inline preview with controls');
await shot('18b-video-wide');
await p.getByRole('button', { name: 'Next' }).click();
await p.waitForTimeout(600);
check(await fits(p), 'tall video fits the inline preview with controls');
await shot('18c-video-tall');
await p.getByRole('button', { name: /Expand/ }).click();
await p.locator('.preview-overlay .media-viewer video').waitFor();
await p.waitForTimeout(600);
check(await fits(p), 'tall video fits the expanded preview');
await shot('18d-video-overlay');
await p.keyboard.press('Escape');

// A workflow from a template; statuses change without new versions and filter the catalog.
const videoUrl = p.url();
const projectUrl = videoUrl.split('/i/')[0];
await p.goto(`${projectUrl}/settings`);
check(await p.getByLabel('Name of status 1').inputValue() === 'Draft', 'every project has a workflow: basic by default');
check((await p.getByRole('button', { name: /Turn off/ }).count()) === 0, 'the workflow cannot be turned off');
await p.getByRole('button', { name: 'Start from a template' }).click();
await p.getByRole('menuitem', { name: 'Social media' }).click();
// Publications in Draft (not in the new list) need a new home; the rest keep theirs by name.
await p.getByLabel(/are in .Draft.\. Move them to/).selectOption('New');
await p.getByRole('button', { name: 'Save', exact: true }).click();
await p.getByText('Workflow saved').waitFor();
check(await p.getByLabel('Name of status 4').inputValue() === 'Scheduled', 'switching to the social media template keeps publications');
await shot('18f-workflow-settings');
await audit(p, 'workflow settings');

await p.goto(`${projectUrl}/members`);
await p.getByLabel('Username').fill('díaz');
await p.getByRole('option', { name: /Bruno Díaz/ }).waitFor();
await shot('18e-member-suggestions');
await audit(p, 'member suggestions');
await p.getByLabel('Username').press('Enter');
check(await p.getByLabel('Username').inputValue() === 'bruno_d', 'picking a suggestion fills the username');
await p.getByRole('button', { name: 'Add', exact: true }).click();
await p.getByText('@bruno_d added as editor').waitFor();
check(true, 'member added from a suggestion');
await p.goto(`${projectUrl}/settings`);

// Appearance: colour, icon and cover image, shown on the projects page and the sidebar.
await p.getByRole('button', { name: '#3d6be0' }).click();
await p.getByRole('button', { name: 'orbit' }).click();
await p.waitForFunction(() => document.querySelector('.appearance-preview svg'));
check(await p.getByRole('button', { name: 'orbit' }).getAttribute('aria-pressed') === 'true', 'appearance: icon chosen');
await audit(p, 'appearance');
await p.goto(base);
await p.getByRole('heading', { name: 'Projects', exact: true }).waitFor();
check(await p.locator('.project-card .project-banner svg').count() === 1, 'projects page shows the icon on the card');
await shot('18g-projects');
await audit(p, 'projects page');
await p.goto(`${projectUrl}/settings`);
await p.locator('.appearance input[type=file]').setInputFiles(`${fixtures}fixture.png`);
await p.waitForFunction(() => document.querySelector('.appearance-preview img'));
await p.goto(base);
await p.locator('.project-card .project-banner img').waitFor();
check(await p.locator('.project-card .project-banner img').evaluate((img) => img.complete && img.naturalWidth > 0), 'cover image loads on the card');
await shot('18h-projects-cover');
await p.goto(`${projectUrl}/settings`);
await p.getByRole('button', { name: 'Remove image' }).click();
await p.waitForFunction(() => !document.querySelector('.appearance-preview img'));
check(true, 'cover image removed');

// Cleanup: suggestions only. Publishing the same file again is suggested as a copy.
await p.goto(`${projectUrl}/cleanup`);
await p.getByRole('heading', { name: 'Cleanup', exact: true }).waitFor();
await p.waitForTimeout(400);
await shot('18i-cleanup');
await audit(p, 'cleanup');
check(await p.getByRole('button', { name: /Delete .* for good|Move .* to the trash/ }).count() === 0 || await p.getByRole('button', { name: /Delete .* for good|Move .* to the trash/ }).first().isDisabled(), 'cleanup acts only on what is selected');
await p.goto(videoUrl);
await p.getByRole('button', { name: 'Status: New. Change status' }).click();
await p.getByRole('menuitem', { name: 'Approved' }).click();
await p.getByText('Moved to Approved').waitFor();
check(await p.getByText('v1', { exact: true }).count() > 0, 'changing the status keeps the version');
await p.goto(projectUrl);
await p.getByRole('radio', { name: /^Pending/ }).waitFor();
await p.getByRole('radio', { name: /^Approved/ }).click();
await p.waitForTimeout(800);
const approved = await p.locator('.item-title').allTextContents();
check(approved.length === 1 && approved[0] === 'Video clips', 'filtering by status shows only that status');
await shot('18g-workflow-catalog');
await audit(p, 'catalog with workflow');
await p.getByRole('radio', { name: 'Any status' }).click();
await p.waitForTimeout(500);

await mp.goto(videoUrl);
await mp.locator('.media-viewer video').waitFor();
await mp.waitForTimeout(600);
check(await fits(mp), 'video fits the preview on mobile');
await mp.screenshot({ path: `${shots}/18e-mobile-video.png` });

// Sign out and the login page.
await p.goto(base);
await p.getByRole('button', { name: 'Account menu' }).click();
await p.getByRole('menuitem', { name: 'Sign out' }).click();
await p.getByRole('heading', { name: 'Sign in to Estudio Demo' }).waitFor();
await shot('19-login');
await audit(p, 'login');
check(true, 'sign out shows branded login');

await browser.close();
console.log(problems.length ? `PROBLEMS:\n${problems.join('\n')}` : 'no console errors');
console.log(`${ok} ok, ${fail} failed`);
process.exit(fail || problems.length ? 1 : 0);
