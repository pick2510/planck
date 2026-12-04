// Runs a WASI program with Node (it has WASI built in), for `cargo xtask web-parity`.
//   node wasi-run.mjs PROGRAM.wasm ARGS…          the current folder is the program's "."
//   node wasi-run.mjs --tests PROGRAM.wasm ARGS…  a test program: the whole file system is open to it (the tests
//                                                 use absolute paths), and PLANCK_TEST_TMP is passed on
import { readFile } from 'node:fs/promises';
import { WASI } from 'node:wasi';
let argv = process.argv.slice(2);
const tests = argv[0] === '--tests';
if (tests) argv = argv.slice(1);
const [wasmPath, ...args] = argv;
const env = tests && process.env.PLANCK_TEST_TMP ? { PLANCK_TEST_TMP: process.env.PLANCK_TEST_TMP } : {};
const preopens = tests ? { '/': '/' } : { '.': process.cwd() };
const wasi = new WASI({ version: 'preview1', args: ['planck', ...args], env, preopens, returnOnExit: true });
const module = await WebAssembly.compile(await readFile(wasmPath));
const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
process.exitCode = wasi.start(instance);
