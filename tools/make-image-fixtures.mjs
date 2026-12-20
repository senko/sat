#!/usr/bin/env node
// Writes the inline-image fixtures: byte streams for kitty graphics
// (fixtures/pty/pi-*.bin and fixtures/hostile/pty/kitty-*.bin) and the small
// PNGs behind them (fixtures/pty/pi-*.png). The streams of pi are made by
// pi's own encoder, imported from the installed pi (pi-tui 1.10.0), so they
// are the bytes that real pi sends. Output is deterministic: no timestamps,
// no random numbers (a fixed LCG), fixed zlib level.
//
// Usage: node tools/make-image-fixtures.mjs [PATH-TO-terminal-image.js]
// Default path: the pi-tui in the global node modules of the development
// machine. Tests do not need node or pi; they read the committed files.

import { writeFileSync } from "node:fs";
import { crc32, deflateSync } from "node:zlib";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const DEFAULT_PI =
  "/opt/node/node-v26.13.0-linux-x64/lib/node_modules/@earendil-works/pi-coding-agent/node_modules/@earendil-works/pi-tui/dist/terminal-image.js";
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const ptyDir = join(root, "fixtures", "pty");
const hostileDir = join(root, "fixtures", "hostile", "pty");
const ti = await import(process.argv[2] ?? DEFAULT_PI);

const ESC = "\x1b";
const ST = `${ESC}\\`;

// ---- PNG encoding (8 bit, filter 0) ----

function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  body.copy(out, 4);
  out.writeUInt32BE(crc32(body), 8 + data.length);
  return out;
}

function ihdr(width, height, colorType) {
  const d = Buffer.alloc(13);
  d.writeUInt32BE(width, 0);
  d.writeUInt32BE(height, 4);
  d[8] = 8; // bit depth
  d[9] = colorType; // 0 gray, 2 RGB, 6 RGBA
  return chunk("IHDR", d);
}

const SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

/** An RGBA PNG; `pixel(x, y)` returns [r, g, b, a]. */
function rgbaPng(width, height, pixel) {
  const raw = Buffer.alloc((width * 4 + 1) * height);
  let o = 0;
  for (let y = 0; y < height; y++) {
    raw[o++] = 0;
    for (let x = 0; x < width; x++) {
      for (const v of pixel(x, y)) raw[o++] = v;
    }
  }
  return Buffer.concat([
    SIGNATURE,
    ihdr(width, height, 6),
    chunk("IDAT", deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** A PNG whose pixels are all zero (a gray image of `width` x `height`). */
function zeroGrayPng(width, height) {
  const row = Buffer.alloc(width + 1);
  const raw = Buffer.concat(Array.from({ length: height }, () => row));
  return Buffer.concat([
    SIGNATURE,
    ihdr(width, height, 0),
    chunk("IDAT", deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

let lcgState = 12345;
function lcg() {
  lcgState = (Math.imul(lcgState, 1103515245) + 12345) >>> 0;
  return lcgState >>> 24;
}

// Image A: 96x48, a red-to-blue gradient with a noisy lower half (so that
// the PNG is larger than one 4096-character chunk). Image B: 40x40, small.
lcgState = 12345;
const pngA = rgbaPng(96, 48, (x, y) =>
  y < 24
    ? [Math.floor((x * 255) / 95), 40, 255 - Math.floor((x * 255) / 95), 255]
    : [lcg(), lcg(), lcg(), 255],
);
const pngB = rgbaPng(40, 40, (x, y) => [
  (x + y) % 2 === 0 ? 255 : 0,
  Math.floor((y * 255) / 39),
  0,
  x < 8 ? 128 : 255,
]);
writeFileSync(join(ptyDir, "pi-image-a.png"), pngA);
writeFileSync(join(ptyDir, "pi-image-b.png"), pngB);

// ---- pi streams ----

const CELL = { widthPx: 9, heightPx: 18 };
ti.setCellDimensions(CELL);
ti.setCapabilities({ images: "kitty", trueColor: true, hyperlinks: true });

const ID_A = 1234;
const ID_B = 77;
const b64 = (png) => png.toString("base64");

/** The lines of pi's Image component: the sequence, then rows-1 empty lines. */
function imageLines(png, imageId, maxWidthCells) {
  const data = b64(png);
  const dims = ti.getPngDimensions(data);
  const r = ti.renderImage(data, dims, { maxWidthCells, imageId, moveCursor: false });
  return { lines: [r.sequence, ...Array(r.rows - 1).fill("")], ...r };
}

const a = imageLines(pngA, ID_A, 20);
const b = imageLines(pngB, ID_B, 6);
const crlf = (lines) => lines.map((l) => `${ESC}[2K${l}\r\n`).join("");
const home = `${ESC}[H`;

// (a) One image as pi's Image component writes it, with text around it.
writeFileSync(
  join(ptyDir, "pi-image.bin"),
  `before\r\n${crlf(a.lines)}after\r\n`,
);

// (b) The scenario, in stages (each stage is one file; the test feeds them in
// order and checks the screen after each one).
const stages = [];
// 1: the screen with image A and image B.
const stage1Lines = ["title", ...a.lines, "between", ...b.lines, "end"];
stages.push(["1-show", `${ESC}[2J${home}${crlf(stage1Lines)}`]);
// 2: pi redraws: it deletes all placements and writes placement-only
// commands (a=p) in place of the transmissions.
const placeA = ti.getKittyImagePlacement(a.lines[0]);
const placeB = ti.getKittyImagePlacement(b.lines[0]);
const replacedLines = [
  "title",
  placeA.replacementLine,
  ...Array(a.rows - 1).fill(""),
  "between",
  placeB.replacementLine,
  ...Array(b.rows - 1).fill(""),
  "end",
];
stages.push([
  "2-replace",
  `${ti.deleteAllKittyPlacements()}${home}${crlf(replacedLines)}`,
]);
// 3: image A with its top 2 rows hidden and 2 rows visible: pi crops the
// line that holds the transmission (y, h and r change; pi's crop works only
// on a line with a payload, so it sends the image again).
const croppedA = ti.cropKittyImageLine(a.lines[0], 2, 2);
stages.push([
  "3-crop",
  `${ti.deleteAllKittyPlacements()}${home}${crlf(["title", croppedA, "", "end"])}`,
]);
// 4: the cropped image placed again without its data (a=p keeps y, h, r).
const placeCropped = ti.getKittyImagePlacement(croppedA);
stages.push([
  "4-crop-replace",
  `${ti.deleteAllKittyPlacements()}${home}${crlf(["title", placeCropped.replacementLine, "", "end"])}`,
]);
// 5: all placements deleted; the image data stays.
stages.push(["5-delete-placements", ti.deleteAllKittyPlacements()]);
// 6: image A placed again, image B deleted with its data.
stages.push([
  "6-delete-image",
  `${home}${crlf(["title", placeA.replacementLine])}${ti.deleteKittyImage(ID_B)}`,
]);
// 7: all images deleted.
stages.push(["7-delete-all", ti.deleteAllKittyImages()]);
for (const [name, bytes] of stages) {
  writeFileSync(join(ptyDir, `pi-scenario-${name}.bin`), bytes);
}
const meta = { a: { columns: a.columns, rows: a.rows }, b: { columns: b.columns, rows: b.rows } };
console.log(JSON.stringify(meta));

// ---- hostile streams ----

const h = (name, bytes) => writeFileSync(join(hostileDir, name), bytes);
const gfx = (keys, payload = "") => `${ESC}_G${keys};${payload}${ST}`;
const tiny = "AAAA"; // 3 bytes: one RGB pixel

// A PNG that claims 10000x10000 and has a valid 100 MB stream of zeros
// (decoded to RGBA: 400 MB, over the storage limit).
h("kitty-png-bomb.bin", gfx("a=T,f=100,i=1,q=2", b64(zeroGrayPng(10000, 10000))));
// IHDR claims 10000x10000, data is a few bytes (truncated stream).
{
  const bad = Buffer.concat([
    SIGNATURE,
    ihdr(10000, 10000, 6),
    chunk("IDAT", deflateSync(Buffer.alloc(16), { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
  h("kitty-png-header-bomb.bin", gfx("a=T,f=100,i=2,q=2", b64(bad)));
}
// Dimensions over 10,000 and over 2^31 in the header, with and without s/v.
{
  const parts = [];
  let id = 10;
  for (const [w, hh] of [[10001, 1], [1, 10001], [20000, 20000], [65535, 65535], [0x7fffffff, 0x7fffffff], [0, 0], [0, 5]]) {
    const png = Buffer.concat([SIGNATURE, ihdr(w, hh, 6), chunk("IDAT", deflateSync(Buffer.alloc(8))), chunk("IEND", Buffer.alloc(0))]);
    parts.push(gfx(`a=T,f=100,i=${id++},q=1`, b64(png)));
    parts.push(gfx(`a=T,f=32,s=${w},v=${hh},i=${id++},q=1`, tiny));
  }
  h("kitty-dimensions.bin", parts.join(""));
}
// Invalid zlib in a PNG, invalid PNG (signature, CRC, chunk order, odd
// types), and raw data with o=z that is not zlib.
{
  const good = pngB;
  const badCrc = Buffer.from(good);
  badCrc[badCrc.length - 1] ^= 0xff; // IEND CRC
  const badIdatCrc = Buffer.from(good);
  badIdatCrc[40] ^= 0xff; // inside the first IDAT
  const garbageIdat = Buffer.concat([SIGNATURE, ihdr(40, 40, 6), chunk("IDAT", Buffer.from("this is not zlib data at all")), chunk("IEND", Buffer.alloc(0))]);
  const noIdat = Buffer.concat([SIGNATURE, ihdr(40, 40, 6), chunk("IEND", Buffer.alloc(0))]);
  const noHeader = Buffer.concat([SIGNATURE, chunk("IDAT", deflateSync(Buffer.alloc(64))), chunk("IEND", Buffer.alloc(0))]);
  const badSig = Buffer.from(good);
  badSig[1] = 0;
  const palette = Buffer.concat([SIGNATURE, (() => { const d = Buffer.alloc(13); d.writeUInt32BE(4, 0); d.writeUInt32BE(4, 4); d[8] = 8; d[9] = 3; return chunk("IHDR", d); })(), chunk("IDAT", deflateSync(Buffer.alloc(20))), chunk("IEND", Buffer.alloc(0))]);
  const sixteen = Buffer.concat([SIGNATURE, (() => { const d = Buffer.alloc(13); d.writeUInt32BE(4, 0); d.writeUInt32BE(4, 4); d[8] = 16; d[9] = 6; return chunk("IHDR", d); })(), chunk("IDAT", deflateSync(Buffer.alloc(4 * 33))), chunk("IEND", Buffer.alloc(0))]);
  const parts = [];
  let id = 100;
  for (const png of [badCrc, badIdatCrc, garbageIdat, noIdat, noHeader, badSig, palette, sixteen, good.subarray(0, 30), good.subarray(0, 1), Buffer.alloc(0), Buffer.from("not a png")]) {
    parts.push(gfx(`a=T,f=100,i=${id++},q=1`, b64(png)));
  }
  parts.push(gfx(`a=T,f=24,s=2,v=2,o=z,i=${id++},q=1`, b64(Buffer.from("not zlib either"))));
  parts.push(gfx(`a=T,f=24,s=2,v=2,o=z,i=${id++},q=1`, b64(deflateSync(Buffer.alloc(5))))); // wrong length
  parts.push(gfx(`a=T,f=24,s=2,v=2,o=z,i=${id++},q=1`, b64(deflateSync(Buffer.alloc(12))))); // right length
  parts.push(gfx(`a=T,f=100,i=${id++},q=1`, b64(deflateSync(good)))); // zlib around a PNG, no o=z
  h("kitty-png-invalid.bin", parts.join(""));
}
// Compressed raw data that inflates to far more than s x v x 3 bytes.
h(
  "kitty-zlib-bomb.bin",
  gfx("a=T,f=24,s=2,v=2,o=z,i=300,q=1", b64(deflateSync(Buffer.alloc(100 * 1024 * 1024), { level: 9 }))) +
    gfx("a=T,f=32,s=5000,v=5000,o=z,i=301,q=1", b64(deflateSync(Buffer.alloc(100 * 1024 * 1024), { level: 9 }))),
);
// Chunk sequences that never finish: many starts, interleaved commands,
// a chunk with another action, a new start inside a sequence, an end
// without a start.
{
  const parts = [];
  for (let i = 0; i < 300; i++) {
    parts.push(gfx(`a=T,f=24,s=2,v=2,i=${400 + i},m=1,q=1`, "AAAA"));
    if (i % 7 === 0) parts.push(`text ${i}\r\n`);
    if (i % 11 === 0) parts.push(gfx("a=q,i=31,s=1,v=1,f=24,q=1", tiny));
    if (i % 13 === 0) parts.push(gfx("m=1", "AAAA"));
  }
  parts.push(gfx("m=0", "AAAA"));
  parts.push(gfx("m=0", "AAAA"));
  parts.push(gfx("a=p,i=400,m=1", ""));
  parts.push(gfx("a=d,d=A,m=1", ""));
  parts.push(gfx("a=T,f=100,i=999,m=1,q=1", "iVBORw0KGgo"));
  h("kitty-chunks-unfinished.bin", parts.join(""));
}
// A flood of small images: 6000 one-pixel images with different IDs and
// image numbers (I=), also with placement.
{
  const parts = [];
  for (let i = 1; i <= 6000; i++) {
    parts.push(i % 2 === 0 ? gfx(`a=T,f=24,s=1,v=1,i=${i},q=2,c=1,r=1`, tiny) : gfx(`a=t,f=24,s=1,v=1,I=${i},q=2`, tiny));
    if (i % 50 === 0) parts.push("\r\n");
  }
  h("kitty-image-flood.bin", parts.join(""));
}
// A flood of placements of one image: 6000 (also with the same placement
// ID, relative, virtual, with tiny and huge sizes).
{
  const parts = [gfx("a=T,f=24,s=1,v=1,i=1,p=1,q=2", tiny)];
  for (let i = 2; i <= 6000; i++) {
    parts.push(gfx(`a=p,i=1,p=${i},c=${(i % 7) + 1},r=${(i % 5) + 1},X=${i % 20},Y=${i % 30},z=${(i % 9) - 4},q=2`));
    if (i % 3 === 0) parts.push(`\x1b[${(i % 20) + 1};${(i % 70) + 1}H`);
    if (i % 100 === 0) parts.push("\r\n".repeat(3));
  }
  parts.push(gfx("a=p,i=1,p=7000,c=60000,r=60000,q=2"));
  parts.push(gfx("a=p,i=1,p=7001,P=1,Q=1,H=-2147483648,V=2147483647,q=2"));
  parts.push(gfx("a=p,i=1,p=7002,P=1,Q=7001,q=2")); // a cycle
  parts.push(gfx("a=p,i=1,p=7001,P=1,Q=7002,q=2"));
  h("kitty-placement-flood.bin", parts.join(""));
}
// Delete floods: every delete target with every kind of argument, 4000
// times, between transmissions.
{
  const parts = [];
  const targets = ["a", "A", "i", "I", "n", "N", "c", "C", "p", "P", "q", "Q", "x", "X", "y", "Y", "z", "Z", "r", "R", "f", "F", "?", ""];
  for (let i = 0; i < 4000; i++) {
    const t = targets[i % targets.length];
    parts.push(gfx(`a=T,f=24,s=1,v=1,i=${(i % 50) + 1},q=2`, tiny));
    parts.push(gfx(`a=d,d=${t},i=${i % 60},p=${i % 9},x=${i % 80},y=${i % 24},z=${(i % 5) - 2},q=2`));
  }
  parts.push(gfx("a=d,d=r,x=0,y=2147483647"));
  parts.push(gfx("a=d,d=R,x=2147483647,y=0"));
  h("kitty-delete-flood.bin", parts.join(""));
}
// Placeholder garbage: virtual placements and U+10EEEE cells with bad
// marks, missing marks, marks out of range, odd colors, wide neighbors,
// a flood of placeholder rows.
{
  const P = "\u{10EEEE}";
  const marks = ["\u0305", "\u030D", "\u030E", "\u0310", "\u0312", "\u033D", "\u033E", "\u033F", "\u0346", "\u034A", "\u034B", "\u034C", "\u0350", "\u0351", "\u0352", "\u0357", "\u035B"];
  const parts = [gfx("a=T,f=24,s=2,v=2,U=1,i=5,c=4,r=3,q=2", "/wAAAP8AAAD/AAAA/wAA")];
  parts.push(gfx("a=T,f=24,s=1,v=1,U=1,i=16777217,c=1,r=1,q=2", tiny));
  parts.push(gfx("a=T,f=24,s=1,v=1,U=1,i=300,p=2,c=0,r=0,q=2", tiny));
  for (let i = 0; i < 3000; i++) {
    const color = i % 3 === 0 ? `${ESC}[38;5;${i % 256}m` : i % 3 === 1 ? `${ESC}[38;2;${i % 256};${(i * 7) % 256};${(i * 13) % 256}m` : `${ESC}[38;5;5m${ESC}[58;5;${i % 256}m`;
    const m1 = marks[i % marks.length];
    const m2 = marks[(i * 3) % marks.length];
    const kind = i % 6;
    let cell;
    if (kind === 0) cell = P + m1 + m2 + m1;
    else if (kind === 1) cell = P;
    else if (kind === 2) cell = P + "\u0301\u0302\u0303";
    else if (kind === 3) cell = P + m1 + "界";
    else if (kind === 4) cell = P + m1 + P + m2 + P;
    else cell = "a" + P + m2;
    parts.push(color + cell.repeat((i % 5) + 1) + (i % 4 === 0 ? "\r\n" : ""));
  }
  parts.push(`${ESC}[0m${ESC}[2J${ESC}[H${P}${marks.join("")}${P}`);
  h("kitty-placeholder-garbage.bin", parts.join(""));
}
// Animation floods: many frames, bad frame numbers, bad actions, huge
// gaps, loops, composition modes, frames of other images.
{
  const parts = [gfx("a=T,f=24,s=2,v=2,i=1,q=2", "/wAAAP8AAAD/AAAA/wAA")];
  for (let i = 0; i < 3000; i++) {
    parts.push(gfx(`a=f,i=1,r=${i % 5},c=${i % 7},z=${(i % 3) * 40 - 20},s=${(i % 3) + 1},v=${(i % 3) + 1},f=24,x=${i % 4},y=${i % 4},X=${i % 2},Y=${i % 2},q=2`, "/wAAAP8AAAD/AAAA/wAAAP8AAAD/"));
  }
  for (const frame of [0, 1, 2, 3, 99, 4294967295, 2147483648]) {
    parts.push(gfx(`a=a,i=1,s=${[0, 1, 2, 3][frame % 4]},r=${frame},c=${frame},z=${frame},v=${frame},q=2`));
    parts.push(gfx(`a=c,i=1,r=${frame},c=${frame},z=-1,q=2`));
  }
  for (let i = 0; i < 500; i++) {
    parts.push(gfx(`a=a,i=${(i % 4) + 1},s=3,v=${i % 9},r=${i % 6},z=${i * 1000},q=2`));
    parts.push(gfx(`a=f,i=${(i % 4) + 1},r=${i},q=2`, "AAAA"));
    parts.push(gfx(`a=d,d=${i % 2 === 0 ? "i" : "I"},i=${(i % 4) + 1},q=2`));
    parts.push(gfx(`a=T,f=24,s=2,v=2,i=${(i % 4) + 1},q=2`, "/wAAAP8AAAD/AAAA/wAA"));
  }
  h("kitty-animation-flood.bin", parts.join(""));
}
// File, temporary file and shared memory requests: /dev/zero, a missing
// path, a path in /tmp and /dev/shm with the magic name, a path with a NUL
// and with "..", an empty name.
{
  const p = (s) => Buffer.from(s).toString("base64");
  const parts = [];
  for (const [t, path] of [
    ["f", "/dev/zero"],
    ["f", "/nonexistent/path/image.png"],
    ["f", "/dev/stdin"],
    ["f", "/proc/self/mem"],
    ["f", "/etc/passwd"],
    ["t", "/dev/zero"],
    ["t", "/tmp/tty-graphics-protocol-missing"],
    ["t", "/tmp/tty-graphics-protocol-../../dev/zero"],
    ["t", "/dev/shm/tty-graphics-protocol-missing"],
    ["s", "/dev/zero"],
    ["s", "sat-no-such-shm"],
    ["s", ""],
    ["f", "a\0b"],
    ["f", ""],
  ]) {
    for (const f of ["24", "32", "100"]) {
      parts.push(gfx(`a=T,t=${t},f=${f},s=100,v=100,i=${parts.length + 1},q=1`, p(path)));
      parts.push(gfx(`a=q,t=${t},f=${f},s=1,v=1,i=${parts.length + 1}`, p(path)));
    }
  }
  parts.push(gfx("a=T,t=f,f=24,s=100000,v=100000,S=2147483647,O=2147483647,i=900,q=1", p("/dev/zero")));
  parts.push(gfx("a=T,t=f,f=100,S=-1,O=-1,i=901,q=1", p("/dev/zero")));
  h("kitty-media-requests.bin", parts.join(""));
}
