// Thin zero-dependency WebAssembly loader for `pkg/borrir_wasm.wasm`.

const encoder = new TextEncoder();
const decoder = new TextDecoder();

let instance = null;

export async function initWasm(url = "pkg/borrir_wasm.wasm") {
  if (instance) return instance;
  const resp = await fetch(url);
  if (!resp.ok) {
    throw new Error(`failed to fetch ${url}: HTTP ${resp.status}`);
  }
  const bytes = await resp.arrayBuffer();
  const { instance: inst } = await WebAssembly.instantiate(bytes, {});
  instance = inst;
  return inst;
}

export function checkIr(source, strict = false) {
  if (!instance) {
    throw new Error("borrir wasm not initialized");
  }
  const { memory, borrir_alloc, borrir_dealloc, borrir_check_json } = instance.exports;
  const srcBytes = encoder.encode(source);
  const srcPtr = srcBytes.length > 0 ? borrir_alloc(srcBytes.length) : 0;
  if (srcBytes.length > 0) {
    new Uint8Array(memory.buffer, srcPtr, srcBytes.length).set(srcBytes);
  }

  const packed = borrir_check_json(srcPtr, srcBytes.length, strict ? 1 : 0);
  if (srcBytes.length > 0) {
    borrir_dealloc(srcPtr, srcBytes.length);
  }

  const outPtr = Number(packed >> 32n);
  const outLen = Number(packed & 0xffffffffn);
  const outBytes = new Uint8Array(memory.buffer, outPtr, outLen).slice();
  borrir_dealloc(outPtr, outLen);

  return JSON.parse(decoder.decode(outBytes));
}
