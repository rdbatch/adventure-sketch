import { useEffect, useId, useState, type ClipboardEvent, type DragEvent } from "react";
import { ImageUp } from "lucide-react";
import { Banner } from "../ui";
import { useImageExtraction } from "./useImageExtraction";

type Form = Parameters<typeof useImageExtraction>[0];

/**
 * Fills a form from a screenshot: choose a file, drop one here, or paste one while this box has focus.
 * `onFill` gets the fields the server read and returns how many it applied (the form decides what to keep).
 */
export function ImageFill({
  form,
  near,
  onFill,
  onBusy,
}: {
  form: Form;
  near?: string;
  onFill: (fields: Record<string, string>) => number | void;
  /** Told when reading starts and ends, so the form can lock its fields meanwhile. */
  onBusy?: (busy: boolean) => void;
}) {
  const { run, busy, error, reset } = useImageExtraction(form, near);
  useEffect(() => onBusy?.(busy), [busy, onBusy]);
  const [note, setNote] = useState<string>();
  const [over, setOver] = useState(false);
  const id = useId();

  const go = async (file?: File | Blob | null) => {
    if (!file) return;
    setNote(undefined);
    const fields = await run(file);
    if (!fields) return;
    const found = Object.keys(fields).length;
    const n = found ? (onFill(fields) ?? found) : 0;
    setNote(
      !found
        ? "No details found in that image."
        : n
          ? `Filled ${n} ${n === 1 ? "field" : "fields"}.`
          : "Nothing new to fill. Fields you already filled were kept.",
    );
  };

  const onPaste = (e: ClipboardEvent) => {
    const img = Array.from(e.clipboardData.files).find((f) => f.type.startsWith("image/"));
    if (!img) return; // plain text pastes are left alone
    e.preventDefault();
    void go(img);
  };
  const onDrop = (e: DragEvent) => {
    e.preventDefault();
    setOver(false);
    void go(e.dataTransfer.files[0]);
  };

  return (
    <div className="imagefill-wrap">
      <div
        className={`imagefill${over ? " over" : ""}`}
        role="group"
        aria-label="Fill from an image"
        tabIndex={0}
        onPaste={onPaste}
        onDragOver={(e) => {
          e.preventDefault();
          setOver(true);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={onDrop}
      >
        <input
          id={id}
          className="sr-only"
          type="file"
          accept="image/png,image/jpeg,image/webp"
          disabled={busy}
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = ""; // the file is not kept; the same one can be picked again
            void go(f);
          }}
        />
        <label htmlFor={id} className="button secondary">
          <ImageUp size={16} aria-hidden="true" />
          {busy ? "Reading image…" : "Fill from screenshot"}
        </label>
        <small className="muted">Or paste or drop an image here. It is read once and not saved.</small>
      </div>
      {error && (
        <Banner
          action={
            <button type="button" className="secondary small" onClick={reset}>
              Dismiss
            </button>
          }
        >
          {error}
        </Banner>
      )}
      {note && !error && <Banner kind="info">{note}</Banner>}
    </div>
  );
}
