import { useCallback, useRef, useState } from "react";
import { api, type ExtractionForm } from "../api/api";
import { errorMessage } from "../api/client";
import { dataUrl } from "../lib/image";

/** Types a user may pick. WebP is re-encoded as JPEG before sending. */
export const IMAGE_TYPES = ["image/png", "image/jpeg", "image/webp"];
/** Types the server accepts (both its vision model and its OCR read them). */
const SENT_TYPES = ["image/png", "image/jpeg"];
/** The server refuses more than 3.5 MB. */
// Same limit as the server (`MAX_IMAGE_BYTES` in the domain crate, "3.5 MB" in docs/openapi.yaml).
export const MAX_UPLOAD = 3_500_000;
/** Files larger than this are never read. */
export const MAX_INPUT = 25_000_000;
/** Images at or under this size are sent as they are. */
const SMALL = 1_000_000;
const MAX_SIDE = 2000;

type Form = ExtractionForm;

const mb = (n: number) => `${(n / 1e6).toFixed(1)} MB`;

/** Draws the image at most MAX_SIDE px on its longest side and encodes it as JPEG. Rejects when the browser cannot decode or encode it. */
async function downscale(file: Blob): Promise<Blob> {
  // A data: URL, not a blob: one: the page policy allows data: images only.
  const img = new Image();
  img.src = await dataUrl(file);
  await img.decode();
  const k = Math.min(1, MAX_SIDE / Math.max(img.naturalWidth, img.naturalHeight));
  const w = Math.max(1, Math.round(img.naturalWidth * k));
  const h = Math.max(1, Math.round(img.naturalHeight * k));
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("no canvas");
  ctx.fillStyle = "#fff"; // JPEG has no transparency
  ctx.fillRect(0, 0, w, h);
  ctx.drawImage(img, 0, 0, w, h);
  const out = await new Promise<Blob | null>((res) => canvas.toBlob(res, "image/jpeg", 0.85));
  if (!out) throw new Error("no encode");
  return out;
}

/**
 * Reads form fields from one image through the API. The file is checked, shrunk if needed and sent;
 * nothing of it is kept after the call (no state, no storage). `run` resolves to the fields, or undefined after an error.
 */
export function useImageExtraction(form: Form, near?: string) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const working = useRef(false);

  const run = useCallback(
    async (file: File | Blob): Promise<Record<string, string> | undefined> => {
      if (working.current) return undefined;
      setError(undefined);
      if (!IMAGE_TYPES.includes(file.type)) {
        setError("Use a PNG, JPEG or WebP image.");
        return undefined;
      }
      if (file.size === 0) {
        setError("That image is empty.");
        return undefined;
      }
      if (file.size > MAX_INPUT) {
        setError(`That image is too large (${mb(file.size)}). The limit is ${mb(MAX_INPUT)}.`);
        return undefined;
      }
      working.current = true;
      setBusy(true);
      try {
        let body: Blob = file;
        if (file.size > SMALL || !SENT_TYPES.includes(file.type)) {
          try {
            body = await downscale(file);
          } catch {
            body = file; // the browser could not shrink it: send the original if it fits
          }
        }
        if (!SENT_TYPES.includes(body.type)) {
          setError("This browser could not convert that image. Use a PNG or JPEG image.");
          return undefined;
        }
        if (body.size > MAX_UPLOAD) {
          setError(`That image is too large to send (${mb(body.size)}). Crop it or use a smaller screenshot.`);
          return undefined;
        }
        return (await api.extract(form, body, near)).fields;
      } catch (e) {
        setError(errorMessage(e));
        return undefined;
      } finally {
        working.current = false;
        setBusy(false);
      }
    },
    [form, near],
  );

  const reset = useCallback(() => setError(undefined), []);
  return { run, busy, error, reset };
}
