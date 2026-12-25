// Makes the flags of the currencies and the signs of the coins again (plugins/currency/flags), from flag-icons and
// cryptocurrency-icons:
//
//   cd tools/flags && npm install --no-save --ignore-scripts flag-icons@7.9.0 cryptocurrency-icons@0.18.1 @resvg/resvg-js@2.6.2 && node make.mjs
//
// A currency's flag is that of the first two letters of its code. One that several countries share, or none any more, has
// a plate with its code.
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { Resvg } from '@resvg/resvg-js';

const plugin = new URL('../../plugins/currency/', import.meta.url);
const svgs = new URL('./node_modules/flag-icons/', import.meta.url);
const out = new URL('flags/', plugin);
const table = new URL('src/flags.rs', plugin);
mkdirSync(out, { recursive: true });
// The pictures that were made the last time.
const before = existsSync(table) ? readFileSync(table, 'utf8').matchAll(/"\.\.\/flags\/([a-z-]+\.png)"/g) : [];
const old = new Set([...before].map(([, name]) => name));

// Twice the box of a row's icon, which is 28 wide: sharp at 200 %, and not so large that it flickers at 100 %.
const WIDTH = 64;
const frame = (inside) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 24">
<clipPath id="r"><rect width="32" height="24" rx="4"/></clipPath><g clip-path="url(#r)">${inside}</g>
<rect x=".5" y=".5" width="31" height="23" rx="3.5" fill="none" stroke="#808080" stroke-opacity=".45"/></svg>`;

const money = readFileSync(new URL('src/money.rs', plugin), 'utf8');
const lines = [];
const made = new Set();
for (const [, code] of money.matchAll(/^    c\("([A-Z]{3})"/gm)) {
    const country = code.slice(0, 2).toLowerCase();
    const svg = new URL(`flags/4x3/${country}.svg`, svgs);
    const flag = existsSync(svg);
    const name = flag ? country : code.toLowerCase();
    const inside = flag
        ? `<image width="32" height="24" href="data:image/svg+xml;base64,${readFileSync(svg).toString('base64')}"/>`
        : `<rect width="32" height="24" fill="#5b6b82"/><text x="16" y="16" font-family="Segoe UI" font-weight="700" font-size="11" fill="#fff" text-anchor="middle">${code}</text>`;
    // The system's fonts take long to read.
    const font = { loadSystemFonts: !flag };
    const picture = new Resvg(frame(inside), { font, fitTo: { mode: 'width', value: WIDTH } }).render();
    writeFileSync(new URL(`${name}.png`, out), picture.asPng());
    made.add(`${name}.png`);
    lines.push(`    ("${code}", include_bytes!("../flags/${name}.png")),`);
}
const currencies = lines.length;
const round = { font: { loadSystemFonts: false }, fitTo: { mode: 'width', value: (WIDTH / 4) * 3 } };
const signs = new URL('./node_modules/cryptocurrency-icons/', import.meta.url);
for (const [, code] of money.matchAll(/^    x\("([A-Z]+)"/gm)) {
    // As high as a flag, and round.
    const svg = readFileSync(new URL(`svg/color/${code.toLowerCase()}.svg`, signs));
    const picture = new Resvg(svg, round).render();
    // No country has a code with this in it.
    const name = `coin-${code.toLowerCase()}`;
    writeFileSync(new URL(`${name}.png`, out), picture.asPng());
    made.add(`${name}.png`);
    lines.push(`    ("${code}", include_bytes!("../flags/${name}.png")),`);
}
// What is no money, in the places where there is room for one more.
const strokes = { plus: 'M12 6.5v11M6.5 12h11', order: 'M8.5 17V7M5.5 10l3-3 3 3M15.5 7v10M12.5 14l3 3 3-3' };
for (const [name, stroke] of Object.entries(strokes)) {
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="12" fill="#808080" fill-opacity=".22"/>
<path d="${stroke}" fill="none" stroke="#2f80ed" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
    writeFileSync(new URL(`${name}.png`, out), new Resvg(svg, round).render().asPng());
    made.add(`${name}.png`);
}
writeFileSync(new URL('LICENSE-cryptocurrency-icons', plugin), readFileSync(new URL('LICENSE.md', signs)));
writeFileSync(new URL('LICENSE-flag-icons', plugin), readFileSync(new URL('LICENSE', svgs)));
writeFileSync(
    table,
    `//! The flags of the currencies, as PNGs of 64 by 48, and the signs of the coins, of 48 by 48. Written by
//! \`tools/flags/make.mjs\`, from flag-icons (MIT) and cryptocurrency-icons (CC0).

use crate::typed::Money;

pub fn flag(of: Money) -> Option<&'static [u8]> {
    let (_, png) = FLAGS.iter().find(|(code, _)| *code == of.code)?;
    Some(png)
}

/// For one more, and for another order.
pub const PLUS: &[u8] = include_bytes!("../flags/plus.png");
pub const ORDER: &[u8] = include_bytes!("../flags/order.png");

/// In the order of [\`crate::money::all\`].
#[rustfmt::skip]
static FLAGS: [(&str, &[u8]); ${lines.length}] = [
${lines.join('\n')}
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::money::all;

    #[test]
    fn every_currency_has_its_own_in_the_same_place() {
        assert_eq!(FLAGS.len(), all().count());
        for (money, (code, png)) in all().zip(FLAGS) {
            assert_eq!(money.code, code);
            assert!(png.starts_with(b"\\x89PNG"), "{code}");
        }
    }
}
`,
);
// Those that are shown no more, and nothing else that may be there.
for (const name of old) if (!made.has(name)) rmSync(new URL(name, out), { force: true });
console.log(currencies, 'currencies', lines.length - currencies, 'coins', made.size, 'pictures');
