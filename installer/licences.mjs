// Rebuilds assets/Licences.txt from everything the app is built with.
// Run it after changing the dependencies: node installer/licences.mjs
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

const root = join(import.meta.dirname, '..');
const cargo = (...args) => execFileSync('cargo', args, { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 });
const target = 'x86_64-pc-windows-msvc';
const used = new Set(cargo('tree', '-e', 'normal', '--target', target, '--prefix', 'none', '-f', '{p}').split('\n')
  .map((l) => l.match(/^(\S+) v(\S+)/)).filter(Boolean).map((m) => `${m[1]} ${m[2]}`));
const packages = JSON.parse(cargo('metadata', '--format-version', '1', '--filter-platform', target)).packages
  .filter((p) => p.source && used.has(`${p.name} ${p.version}`))
  .sort((a, b) => a.name.localeCompare(b.name));

const texts = new Map();
const missing = [];
for (const p of packages) {
  const dir = dirname(p.manifest_path);
  const files = readdirSync(dir, { withFileTypes: true }).filter((f) => f.isFile() && /^(licen[cs]e|copying|notice|copyright)/i.test(f.name));
  if (!files.length) missing.push(`${p.name} (${p.license})`);
  for (const f of files) {
    const text = readFileSync(join(dir, f.name), 'utf8').replace(/\r\n/g, '\n').trim();
    texts.set(text, [...(texts.get(text) ?? []), p.name]);
  }
}
const rule = '='.repeat(78);
const read = (f) => readFileSync(join(root, 'assets', f), 'utf8').replace(/\r\n/g, '\n').trim();
const out = [
  'SiR Audio is built with the work of others. These are their licences.',
  `${rule}\nBarlow typeface\n${rule}\n\n${read('Barlow-OFL.txt')}`,
  `${rule}\nPhosphor icons\n${rule}\n\n${read('Phosphor-MIT.txt')}`,
  `${rule}\nusbip-win2, the sound device driver (its unmodified installer comes with ours)\n${rule}\n\n${read('usbip-win2-BSD.txt')}`,
  `${rule}\nCLI11, inside the usbip-win2 installer\n${rule}\n\n${read('CLI11-BSD.txt')}`,
  `${rule}\nwxWidgets, inside the usbip-win2 installer (source: https://github.com/wxWidgets/wxWidgets)\n${rule}\n\n${read('wxWidgets-licence.txt')}`,
  `${rule}\nRust libraries\n${rule}\n\n${packages.map((p) => `${p.name} ${p.version}: ${p.license ?? 'see below'}`).join('\n')}`,
  ...[...texts].map(([text, names]) => `${rule}\n${[...new Set(names)].join(', ')}\n${rule}\n\n${text}`),
].join('\n\n');
writeFileSync(join(root, 'assets', 'Licences.txt'), out.replace(/\n/g, '\r\n') + '\r\n');
console.log(`${packages.length} libraries, ${texts.size} texts. Without a licence file: ${missing.join(', ') || 'none'}`);
