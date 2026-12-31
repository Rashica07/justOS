// Drives a scene page in Chromium. stdin: {cfg, page, times[], plan}.
// plan=true: prints JSON [subframes(t) ...]. Otherwise writes every screenshot
// to stdout as <uint32 length><png bytes>. Used by video.py.
const { chromium } = require('playwright');
(async () => {
  let input = '';
  for await (const c of process.stdin) input += c;
  const { cfg, page: url, times, plan } = JSON.parse(input);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1080, height: 1920 }, deviceScaleFactor: 1 });
  page.on('pageerror', e => console.error('page error:', e.message));
  await page.addInitScript(`window.CFG = ${JSON.stringify(cfg)};`);
  await page.goto(url);
  await page.evaluate(() => window.ready);
  if (plan) {
    process.stdout.write(JSON.stringify(await page.evaluate(ts => ts.map(t => window.subframes(t)), times)));
  } else {
    for (const t of times) {
      await page.evaluate(t => window.render(t), t);
      const png = await page.screenshot({ type: 'png' });
      const len = Buffer.alloc(4); len.writeUInt32LE(png.length);
      if (!process.stdout.write(len)) await new Promise(r => process.stdout.once('drain', r));
      if (!process.stdout.write(png)) await new Promise(r => process.stdout.once('drain', r));
    }
  }
  await browser.close();
})().catch(e => { console.error(e); process.exit(1); });
