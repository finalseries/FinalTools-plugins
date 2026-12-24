// Makes the flags of the currencies again (plugins/currency/flags), from flag-icons:
//
//   cd tools/flags && npm install --no-save --ignore-scripts flag-icons@7.9.0 @resvg/resvg-js@2.6.2 && node make.mjs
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
const before = existsSync(table) ? readFileSync(table, 'utf8').matchAll(/"\.\.\/flags\/([a-z]+\.png)"/g) : [];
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
    const picture = new Resvg(frame(inside), { fitTo: { mode: 'width', value: WIDTH } }).render();
    writeFileSync(new URL(`${name}.png`, out), picture.asPng());
    made.add(`${name}.png`);
    lines.push(`    ("${code}", include_bytes!("../flags/${name}.png")),`);
}
writeFileSync(new URL('LICENSE-flag-icons', plugin), readFileSync(new URL('LICENSE', svgs)));
writeFileSync(
    table,
    `//! The flags of the currencies, as PNGs of 64 by 48. Written by \`tools/flags/make.mjs\`, from flag-icons (MIT).

/// In the order of [\`crate::money::CURRENCIES\`].
#[rustfmt::skip]
pub static FLAGS: [(&str, &[u8]); ${lines.length}] = [
${lines.join('\n')}
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::money::CURRENCIES;

    #[test]
    fn every_currency_has_its_own_in_the_same_place() {
        assert_eq!(FLAGS.len(), CURRENCIES.len());
        for (money, (code, png)) in CURRENCIES.iter().zip(FLAGS) {
            assert_eq!(money.code, code);
            assert!(png.starts_with(b"\\x89PNG"), "{code}");
        }
    }
}
`,
);
// Those that are shown no more, and nothing else that may be there.
for (const name of old) if (!made.has(name)) rmSync(new URL(name, out), { force: true });
console.log(lines.length, 'currencies', made.size, 'pictures');
