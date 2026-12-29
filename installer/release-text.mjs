// Prints the text of a GitHub release: this version's part of CHANGELOG.md and
// one line about the download. `node installer/release-text.mjs <version> [sha256]`,
// without a checksum for versions that are source only.
import { readFileSync } from 'node:fs';

const [version, sum] = process.argv.slice(2);
const log = readFileSync(new URL('../CHANGELOG.md', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const part = log.split(/^(?=## \[)/m).find(p => p.startsWith(`## [${version}]`));
if (!part) throw new Error(`CHANGELOG.md has nothing about ${version}`);
if (sum && !/^[0-9a-f]{64}$/.test(sum)) throw new Error('That is not a SHA-256');
const home = 'https://github.com/KaMiKaZeE1221/SiR-Audio';
const end = sum ? `[How to install](${home}#download) · SHA-256 of the installer: \`${sum}\`` : `Source only. [Get the latest installer](${home}/releases/latest)`;
process.stdout.write(`## What's new\n\n${part.slice(part.indexOf('\n')).trim()}\n\n---\n\n${end}\n`);
