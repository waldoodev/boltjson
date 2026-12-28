// Runs a program that was built for wasm32-wasip1: node tools/check/wasi.mjs PROGRAM [ARGUMENT ...]
import { readFile } from "node:fs/promises";
import { WASI } from "node:wasi";

const [program, ...rest] = process.argv.slice(2);
const names = Object.keys(process.env).filter((name) => name.startsWith("BOLTJSON_"));
const env = Object.fromEntries(names.map((name) => [name, process.env[name]]));
const wasi = new WASI({ version: "preview1", args: [program, ...rest], env, returnOnExit: true });
const { instance } = await WebAssembly.instantiate(await readFile(program), wasi.getImportObject());
process.exitCode = wasi.start(instance);
