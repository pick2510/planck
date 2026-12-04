// Runs a WASI program (the first argument) with the rest as its arguments, the current folder preopened as ".".
// Used by `cargo xtask web-parity` (Node has WASI built in).
import { readFile } from 'node:fs/promises';
import { WASI } from 'node:wasi';
const [wasmPath, ...args] = process.argv.slice(2);
const wasi = new WASI({ version: 'preview1', args: ['planck-cli', ...args], env: {}, preopens: { '.': process.cwd() }, returnOnExit: true });
const module = await WebAssembly.compile(await readFile(wasmPath));
const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
process.exitCode = wasi.start(instance);
