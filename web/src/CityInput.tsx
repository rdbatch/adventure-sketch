import { useEffect, useId, useRef, useState } from "react";
import { api } from "./api/api";
import type { S } from "./api/client";
import { track } from "./rum";

export type City = S["CitySuggestion"];

/** Text input with city suggestions from GET /meta/cities. Any free text is still allowed. */
export function CityInput({
  id,
  value,
  required,
  onText,
  onPick,
}: {
  id: string;
  value: string;
  required?: boolean;
  onText: (v: string) => void;
  onPick: (c: City) => void;
}) {
  const [items, setItems] = useState<City[]>([]);
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const seq = useRef(0);
  const typed = useRef(false); // only a typed change asks the API, not a pick or the initial value
  const list = useId();

  useEffect(() => {
    if (!typed.current) return;
    const q = value.trim();
    const mine = ++seq.current;
    if (q.length < 2) {
      setItems([]);
      setOpen(false);
      return;
    }
    const t = setTimeout(() => {
      api
        .searchCities(q)
        .then((r) => {
          if (mine !== seq.current) return;
          setItems(r);
          setActive(-1);
          setOpen(r.length > 0);
          if (r.length === 0) track("city_typeahead_no_results", { queryLength: q.length });
        })
        .catch(() => mine === seq.current && setOpen(false)); // free text still works without suggestions
    }, 150);
    return () => clearTimeout(t);
  }, [value]);

  const pick = (c: City) => {
    seq.current++;
    typed.current = false;
    setOpen(false);
    setItems([]);
    onPick(c);
  };

  return (
    <div className="combo">
      <input
        id={id}
        role="combobox"
        aria-expanded={open}
        aria-controls={list}
        aria-autocomplete="list"
        aria-activedescendant={active >= 0 ? `${list}-${active}` : undefined}
        autoComplete="off"
        value={value}
        required={required}
        maxLength={200}
        onChange={(e) => {
          typed.current = true;
          onText(e.target.value);
        }}
        onBlur={() => setOpen(false)}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" && items.length) {
            e.preventDefault();
            setOpen(true);
            setActive((a) => (a + 1) % items.length);
          } else if (e.key === "ArrowUp" && items.length) {
            e.preventDefault();
            setActive((a) => (a <= 0 ? items.length - 1 : a - 1));
          } else if (e.key === "Enter" && open && active >= 0) {
            e.preventDefault();
            pick(items[active]);
          } else if (e.key === "Escape" && open) {
            e.preventDefault();
            e.stopPropagation();
            setOpen(false);
          }
        }}
      />
      <ul id={list} role="listbox" aria-label="City suggestions" className="combo-list" hidden={!open}>
        {items.map((c, i) => (
          <li
            key={`${c.name}-${c.country}-${c.timezone}-${i}`}
            id={`${list}-${i}`}
            role="option"
            aria-selected={i === active}
            className={i === active ? "active" : ""}
            onMouseDown={(e) => {
              e.preventDefault(); // keep focus in the input so blur does not close the list first
              pick(c);
            }}
          >
            {c.name}, {c.countryName} <small className="muted">{c.timezone}</small>
          </li>
        ))}
      </ul>
    </div>
  );
}
