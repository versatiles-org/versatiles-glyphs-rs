// Renders the test fonts through the WebAssembly package and compares every range with the
// files the CLI writes for the same fonts. Run `npm run build` first. The CLI is run with
// `cargo run`, so the test needs the Rust toolchain.

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import init, { Font } from '../pkg/versatiles_glyphs_wasm.js';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
// Fira Sans for Latin, Greek and Cyrillic, Noto Sans Arabic for synthesized presentation forms.
const fontPaths = ['Fira Sans - Regular.ttf', 'Noto Sans/Noto Sans Arabic - Regular.ttf'].map((file) =>
	join(root, 'testdata', file),
);

await init({ module_or_path: readFileSync(new URL('../pkg/versatiles_glyphs_wasm_bg.wasm', import.meta.url)) });
const font = Font.load(fontPaths.map((path) => readFileSync(path)));

/**
 * Renders the test fonts with the `merge` command of the CLI.
 * @param {string[]} args extra arguments, e.g. `['--sdf-step', '4']`
 * @returns {Map<number, Buffer>} the written ranges by their first code point
 */
function renderWithCli(args = []) {
	const dir = mkdtempSync(join(tmpdir(), 'versatiles-glyphs-'));
	try {
		const out = join(dir, 'glyphs');
		execFileSync('cargo', ['run', '--quiet', '--', 'merge', '-o', out, ...args, ...fontPaths], {
			cwd: root,
			stdio: 'pipe',
		});
		const ranges = new Map();
		for (const name of readdirSync(out)) {
			ranges.set(Number(name.split('-')[0]), readFileSync(join(out, name)));
		}
		return ranges;
	} finally {
		rmSync(dir, { recursive: true });
	}
}

test('every range is byte-identical to the CLI', () => {
	const expected = renderWithCli();
	// All 256 ranges of the BMP, and the supplementary ranges the fonts cover.
	assert.ok(expected.size >= 256, `the CLI wrote ${expected.size} ranges`);
	for (const [start, bytes] of expected) {
		assert.deepEqual(Buffer.from(font.renderRange(start)), bytes, `range ${start}`);
	}
});

test('sdfStep is byte-identical to --sdf-step', () => {
	const expected = renderWithCli(['--sdf-step', '4']);
	for (const start of [0, 1536, 64256, 65024]) {
		assert.deepEqual(Buffer.from(font.renderRange(start, { sdfStep: 4 })), expected.get(start), `range ${start}`);
	}
	// The default step differs, so the option was used.
	assert.notDeepEqual(Buffer.from(font.renderRange(0)), expected.get(0));
});

test('ranges lists the ranges with glyphs', () => {
	const ranges = [...font.ranges()];
	assert.deepEqual(ranges, [...ranges].sort((a, b) => a - b));
	// Latin from Fira Sans, Arabic and its presentation forms from Noto Sans Arabic.
	for (const start of [0, 256, 1536, 64256, 65024]) {
		assert.ok(ranges.includes(start), `range ${start}`);
	}
	// Tibetan is in neither font.
	assert.ok(!ranges.includes(3840));
});

test('name comes from the first file', () => {
	assert.equal(font.name, 'Fira Sans Regular');
});

test('invalid input throws', () => {
	assert.throws(() => Font.load([]), /at least one font file/);
	assert.throws(() => Font.load([new Uint8Array([1, 2, 3])]), /font file 0/);
	assert.throws(() => font.renderRange(100), /multiple of 256/);
	assert.throws(() => font.renderRange(0x110000), /multiple of 256/);
	assert.throws(() => font.renderRange(0, { sdfStep: 3 }), /power of two/);
	assert.throws(() => font.renderRange(0, { sdfStep: 128 }), /power of two/);
	assert.throws(() => font.renderRange(0, { sdfStep: '4' }), /power of two/);
});
