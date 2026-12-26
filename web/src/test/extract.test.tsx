import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { describe, expect, it } from "vitest";
import { ImageFill } from "../extract/ImageFill";
import { useImageExtraction } from "../extract/useImageExtraction";
import { EntityForm, type FieldSpec } from "../ui";
import { server } from "./setup";

const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const png = (size = 64, name = "booking.png") => new File([new Uint8Array([...PNG, ...new Array(size - PNG.length).fill(0)])], name, { type: "image/png" });

/** Counts calls to the extraction endpoint and answers with `fields` (or an error status). */
function mockExtract(fields: Record<string, string>, status = 200) {
  const seen = { calls: 0, type: "" };
  server.use(
    http.post("*/extractions/:form", async ({ request }) => {
      seen.calls++;
      seen.type = request.headers.get("content-type") ?? "";
      if (status === 429) return HttpResponse.json({ code: "rate_limited", message: "Daily limit reached" }, { status });
      if (status === 503) return HttpResponse.json({ code: "unavailable", message: "The image reader is unavailable. Try again later." }, { status });
      return HttpResponse.json({ form: "lodging", fields });
    }),
  );
  return seen;
}

describe("useImageExtraction", () => {
  it("sends the raw image with its content type and returns the fields", async () => {
    const seen = mockExtract({ name: "Hotel Sakura" });
    const { result } = renderHook(() => useImageExtraction("lodging"));
    let out: Record<string, string> | undefined;
    await act(async () => {
      out = await result.current.run(png(100));
    });
    expect(out).toEqual({ name: "Hotel Sakura" });
    expect(seen).toMatchObject({ calls: 1, type: "image/png" }); // body bytes are not checked: jsdom Blobs are not undici Blobs
    expect(result.current.busy).toBe(false);
    expect(result.current.error).toBeUndefined();
  });

  it("rejects a wrong type and an oversize file without calling the API", async () => {
    const seen = mockExtract({});
    const { result } = renderHook(() => useImageExtraction("lodging"));
    await act(async () => {
      await result.current.run(new File(["x"], "a.gif", { type: "image/gif" }));
    });
    expect(result.current.error).toMatch(/PNG, JPEG or WebP/);
    // The test browser cannot shrink images, so a 4 MB original stays over the 3.5 MB cap.
    await act(async () => {
      await result.current.run(png(4_000_000));
    });
    expect(result.current.error).toMatch(/too large/);
    await act(async () => {
      await result.current.run(png(30_000_000));
    });
    expect(result.current.error).toMatch(/too large/);
    // WebP is re-encoded as JPEG first; the test browser cannot, so nothing is sent
    await act(async () => {
      await result.current.run(new File([new Uint8Array(64)], "a.webp", { type: "image/webp" }));
    });
    expect(result.current.error).toMatch(/Use a PNG or JPEG image/);
    expect(seen.calls).toBe(0);
    act(() => result.current.reset());
    expect(result.current.error).toBeUndefined();
  });

  it("sends an image that cannot be shrunk when it fits under the cap", async () => {
    const seen = mockExtract({ name: "x" });
    const { result } = renderHook(() => useImageExtraction("lodging"));
    await act(async () => {
      await result.current.run(png(2_000_000));
    });
    expect(seen.calls).toBe(1);
  });

  it.each([
    [429, /Too many requests/],
    [503, /unavailable/],
  ])("shows a message for a %i response", async (status, msg) => {
    mockExtract({}, status);
    const { result } = renderHook(() => useImageExtraction("lodging"));
    let out: unknown = "unset";
    await act(async () => {
      out = await result.current.run(png());
    });
    expect(out).toBeUndefined();
    expect(result.current.error).toMatch(msg);
  });
});

describe("ImageFill", () => {
  it("reports what it filled and shows errors as an alert", async () => {
    mockExtract({ name: "Hotel Sakura", notes: "n" });
    const user = userEvent.setup({ applyAccept: false });
    let got: Record<string, string> = {};
    render(<ImageFill form="lodging" onFill={(f) => ((got = f), 2)} />);
    await user.upload(screen.getByLabelText("Fill from screenshot"), png());
    expect(await screen.findByText("Filled 2 fields.")).toBeInTheDocument();
    expect(got).toEqual({ name: "Hotel Sakura", notes: "n" });

    await user.upload(screen.getByLabelText("Fill from screenshot"), new File(["x"], "a.txt", { type: "text/plain" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Use a PNG, JPEG or WebP image.");
    expect(screen.queryByText(/Filled 2/)).not.toBeInTheDocument();
  });

  it("accepts a pasted image and ignores pasted text", async () => {
    const seen = mockExtract({ name: "Pasted" });
    let got: Record<string, string> = {};
    render(<ImageFill form="lodging" onFill={(f) => void (got = f)} />);
    const box = screen.getByRole("group", { name: "Fill from an image" });
    const paste = (files: File[]) => {
      const ev = new Event("paste", { bubbles: true, cancelable: true });
      Object.assign(ev, { clipboardData: { files } });
      act(() => void box.dispatchEvent(ev));
      return ev;
    };
    expect(paste([new File(["t"], "t.txt", { type: "text/plain" })]).defaultPrevented).toBe(false);
    expect(seen.calls).toBe(0);
    expect(paste([png()]).defaultPrevented).toBe(true);
    await waitFor(() => expect(got).toEqual({ name: "Pasted" }));
  });

  it("accepts a dropped image", async () => {
    mockExtract({ name: "Dropped" });
    let got: Record<string, string> = {};
    render(<ImageFill form="lodging" onFill={(f) => void (got = f)} />);
    const ev = new Event("drop", { bubbles: true, cancelable: true });
    Object.assign(ev, { dataTransfer: { files: [png()] } });
    act(() => void screen.getByRole("group").dispatchEvent(ev));
    await waitFor(() => expect(got).toEqual({ name: "Dropped" }));
  });
});

describe("EntityForm with extractForm", () => {
  const fields: FieldSpec[] = [
    { key: "name", label: "Name" },
    { key: "checkInDate", key2: "checkOutDate", label: "Check in and out", type: "dateRange" },
    { key: "address", label: "Address" },
  ];

  it("fills only empty fields, keeps typed values and ignores unknown keys", async () => {
    mockExtract({ name: "Hotel Sakura", address: "1-2-3 Shinjuku", checkInDate: "2026-04-02", checkOutDate: "2026-04-06", stopId: "evil", other: "x" });
    const user = userEvent.setup();
    let submitted: Record<string, string> = {};
    render(<EntityForm fields={fields} extractForm="lodging" onSubmit={(v) => void (submitted = v)} />);
    await user.type(screen.getByLabelText("Name"), "My own name");
    await user.upload(screen.getByLabelText("Fill from screenshot"), png());
    expect(await screen.findByText("Filled 2 fields.")).toBeInTheDocument();
    expect(screen.getByLabelText("Name")).toHaveValue("My own name");
    expect(screen.getByLabelText("Address")).toHaveValue("1-2-3 Shinjuku");
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(submitted).toEqual({ name: "My own name", address: "1-2-3 Shinjuku", checkInDate: "2026-04-02", checkOutDate: "2026-04-06" });
  });

  it("locks the fields and Save under a spinner while the image is read", async () => {
    let release = () => {};
    const gate = new Promise<void>((r) => (release = r));
    server.use(
      http.post("*/extractions/:form", async () => {
        await gate;
        return HttpResponse.json({ form: "lodging", fields: { name: "Hotel Sakura", address: "1-2-3 Shinjuku" } });
      }),
    );
    const user = userEvent.setup();
    render(<EntityForm fields={fields} extractForm="lodging" onSubmit={() => {}} />);
    await user.upload(screen.getByLabelText("Fill from screenshot"), png());
    expect(await screen.findByRole("status")).toHaveTextContent("Reading image…");
    expect(screen.getByLabelText("Name")).toBeDisabled();
    expect(screen.getByLabelText("Address")).toBeDisabled();
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
    await user.type(screen.getByLabelText("Name"), "Typed meanwhile");
    expect(screen.getByLabelText("Name")).toHaveValue("");
    release();
    expect(await screen.findByText("Filled 2 fields.")).toBeInTheDocument();
    expect(screen.queryByText("Reading image…")).not.toBeInTheDocument();
    expect(screen.getByLabelText("Name")).toBeEnabled();
    expect(screen.getByLabelText("Name")).toHaveValue("Hotel Sakura");
    expect(screen.getByRole("button", { name: "Save" })).toBeEnabled();
  });

  it("unlocks the fields when reading fails", async () => {
    mockExtract({}, 503);
    const user = userEvent.setup();
    render(<EntityForm fields={fields} extractForm="lodging" onSubmit={() => {}} />);
    await user.upload(screen.getByLabelText("Fill from screenshot"), png());
    expect(await screen.findByText(/unavailable/)).toBeInTheDocument();
    expect(screen.getByLabelText("Name")).toBeEnabled();
  });

  it("says so when every field is already filled", async () => {
    mockExtract({ name: "Other" });
    const user = userEvent.setup();
    render(<EntityForm fields={fields} initial={{ name: "Mine" }} extractForm="lodging" onSubmit={() => {}} />);
    await user.upload(screen.getByLabelText("Fill from screenshot"), png());
    expect(await screen.findByText(/Nothing new to fill/)).toBeInTheDocument();
    expect(screen.getByLabelText("Name")).toHaveValue("Mine");
  });

  it("has no image control without extractForm", () => {
    render(<EntityForm fields={fields} onSubmit={() => {}} />);
    expect(screen.queryByLabelText("Fill from screenshot")).not.toBeInTheDocument();
  });
});
