// Drives reveal.html in Chromium: reads {cfg, page, times[]} as JSON on stdin and
// writes each screenshot to stdout as <uint32 length><png bytes>. Used by reveal.py.
const { chromium } = require('playwright');
(async () => {
  let input = '';
  for await (const c of process.stdin) input += c;
  const { cfg, page: url, times } = JSON.parse(input);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1080, height: 1920 }, deviceScaleFactor: 1 });
  await page.addInitScript(`window.CFG = ${JSON.stringify(cfg)};`);
  await page.goto(url);
  await page.evaluate(() => window.ready);
  for (const t of times) {
    await page.evaluate(t => window.render(t), t);
    const png = await page.screenshot({ type: 'png' });
    const len = Buffer.alloc(4); len.writeUInt32LE(png.length);
    if (!process.stdout.write(len)) await new Promise(r => process.stdout.once('drain', r));
    if (!process.stdout.write(png)) await new Promise(r => process.stdout.once('drain', r));
  }
  await browser.close();
})().catch(e => { console.error(e); process.exit(1); });
