import { chromium } from '@playwright/test';
const b = await chromium.launch({ args: ['--disable-webgpu'] });
const p = await b.newPage({ viewport: { width: 1280, height: 800 } });
await p.addInitScript(() => localStorage.setItem('xtt:name', 'Probe'));
p.on('pageerror', e => console.log('pageerror', String(e).slice(0, 300)));
p.on('console', m => { if (m.type() === 'error') console.log('console.error', m.text().slice(0, 300)); });
const id = 'probe' + Date.now();
await p.goto('http://127.0.0.1:8085/b/' + id);
await p.waitForFunction(() => document.body.dataset.boot === 'ready');
await p.waitForTimeout(500);
const exp = async () => (await (await fetch(`http://127.0.0.1:8085/api/boards/${id}/export`)).json()).elements;
const st = async (l) => console.log(l, JSON.stringify(await p.evaluate(() => ({
  tool: document.body.dataset.tool,
  pressed: [...document.querySelectorAll('#toolbar [data-tool][aria-pressed=true]')].map(b => b.dataset.tool),
  zoom: document.querySelector('#zoom-level').textContent,
  undoDis: document.querySelector('#btn-undo').disabled, redoDis: document.querySelector('#btn-redo').disabled,
  ed: !document.querySelector('#text-editor').hidden,
  panel: (() => { const e = document.querySelector('#style-panel'); const r = e.getBoundingClientRect(); return [Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height), e.hidden]; })(),
}))));
await p.locator('#toolbar [data-tool=text]').click(); await p.waitForTimeout(200);
await st('clicked text button');
await p.mouse.click(800, 500); await p.waitForTimeout(400);
await st('clicked canvas with text');
await p.locator('#board').focus(); await p.keyboard.press('t'); await p.waitForTimeout(200);
await st('pressed t');
await p.mouse.click(700, 400); await p.waitForTimeout(400);
await st('clicked canvas');
await p.keyboard.type('hello 😀 שלום'); await p.waitForTimeout(100);
console.log('active', await p.evaluate(() => document.activeElement?.id + ' ' + document.activeElement?.tagName));
await p.keyboard.press('Escape'); await p.waitForTimeout(400);
console.log('export', JSON.stringify((await exp()).map(e => [e.kind, e.text])));
await p.locator('#toolbar [data-tool=sticky]').click(); await p.mouse.click(500, 500); await p.waitForTimeout(400);
await st('sticky click');
await p.screenshot({ path: process.argv[2] });
await b.close();
