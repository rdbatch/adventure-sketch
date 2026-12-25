import { useEffect, useRef, useState } from "react";
import { Check, Monitor, Moon, Sun } from "lucide-react";

export type Theme = "auto" | "light" | "dark";
const KEY = "adventure-sketch.theme";

export function storedTheme(): Theme {
  try {
    const v = localStorage.getItem(KEY);
    return v === "light" || v === "dark" ? v : "auto";
  } catch {
    return "auto";
  }
}

/** Sets `data-theme` on <html>. "auto" removes it, so the OS setting decides. */
export function applyTheme(t: Theme) {
  const el = document.documentElement;
  if (t === "auto") delete el.dataset.theme;
  else el.dataset.theme = t;
}

function saveTheme(t: Theme) {
  try {
    if (t === "auto") localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, t);
  } catch {
    /* private mode: the choice lasts for this page only */
  }
  applyTheme(t);
}

const OPTIONS: { value: Theme; label: string; icon: typeof Sun }[] = [
  { value: "light", label: "Light", icon: Sun },
  { value: "dark", label: "Dark", icon: Moon },
  { value: "auto", label: "Auto (device)", icon: Monitor },
];

/** Header button that opens a small menu: Light, Dark, Auto. */
export function ThemeMenu() {
  const [theme, setTheme] = useState<Theme>(storedTheme);
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => !wrap.current?.contains(e.target as Node) && setOpen(false);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  const [deviceDark, setDeviceDark] = useState(() => window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false);
  useEffect(() => {
    const mq = window.matchMedia?.("(prefers-color-scheme: dark)");
    if (!mq) return;
    const on = (e: MediaQueryListEvent) => setDeviceDark(e.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);
  const Current = (theme === "auto" ? deviceDark : theme === "dark") ? Moon : Sun;
  const label = `Theme: ${OPTIONS.find((o) => o.value === theme)!.label}`;
  return (
    <div className="menu-wrap" ref={wrap}>
      <button type="button" className="icon-btn" aria-label={label} data-tip={open ? undefined : label} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        <Current size={17} aria-hidden="true" />
      </button>
      {open && (
        <div className="menu" role="menu" aria-label="Theme">
          {OPTIONS.map((o) => (
            <button
              key={o.value}
              type="button"
              role="menuitemradio"
              aria-checked={theme === o.value}
              className="menu-item"
              onClick={() => {
                setTheme(o.value);
                saveTheme(o.value);
                setOpen(false);
              }}
            >
              <o.icon size={16} aria-hidden="true" />
              <span>{o.label}</span>
              {theme === o.value && <Check size={15} className="menu-check" aria-hidden="true" />}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
