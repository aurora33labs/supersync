// Copies pdf.js runtime assets (CMaps, standard fonts, wasm decoders, ICC profiles) into public/pdfjs,
// so the PDF viewer loads them from our own origin (the CSP allows nothing else).
import { cpSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const pdfjs = dirname(createRequire(import.meta.url).resolve('pdfjs-dist/package.json'));
const out = join(root, 'public', 'pdfjs');
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
for (const dir of ['cmaps', 'standard_fonts', 'wasm', 'iccs']) cpSync(join(pdfjs, dir), join(out, dir), { recursive: true });
console.log('pdf.js assets → public/pdfjs');
