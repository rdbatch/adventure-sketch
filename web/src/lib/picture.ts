/** Side of the stored profile picture in pixels. */
const SIDE = 256;
/** The server refuses a JPEG over 100 KB. */
const MAX_BYTES = 100 * 1024;
/** Files larger than this are never read. */
export const MAX_PICTURE_INPUT = 25_000_000;

/** Crops the middle square of an image, scales it to 256 px and returns it as a JPEG data URL under 100 KB. */
export async function squareJpeg(file: Blob): Promise<string> {
  const url = URL.createObjectURL(file);
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    const side = Math.min(img.naturalWidth, img.naturalHeight);
    const canvas = document.createElement("canvas");
    canvas.width = SIDE;
    canvas.height = SIDE;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("no canvas");
    ctx.fillStyle = "#fff"; // JPEG has no transparency
    ctx.fillRect(0, 0, SIDE, SIDE);
    ctx.drawImage(img, (img.naturalWidth - side) / 2, (img.naturalHeight - side) / 2, side, side, 0, 0, SIDE, SIDE);
    for (const q of [0.9, 0.8, 0.7, 0.55, 0.4]) {
      const out = canvas.toDataURL("image/jpeg", q);
      if (out.startsWith("data:image/jpeg") && Math.floor(((out.length - out.indexOf(",") - 1) * 3) / 4) <= MAX_BYTES) return out;
    }
    throw new Error("The picture is too detailed. Pick another one.");
  } finally {
    URL.revokeObjectURL(url);
  }
}
