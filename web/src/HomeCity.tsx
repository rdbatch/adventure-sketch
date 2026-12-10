import { useEffect, useId, useState } from "react";
import { api } from "./api/api";
import { errorMessage, type S } from "./api/client";
import { CityInput } from "./CityInput";
import { useAuthed } from "./auth/auth";
import { Banner } from "./ui";
import { House } from "lucide-react";

/** City typeahead that saves homeCityId. The server sets the home country and currency from the city. */
export function HomeCityPicker({ initial, label = "Home city", onSaved }: { initial?: string; label?: string; onSaved: (u: S["User"]) => void }) {
  const [text, setText] = useState(initial ?? "");
  const [err, setErr] = useState<string>();
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      {err && <Banner>{err}</Banner>}
      <CityInput
        id={id}
        value={text}
        onText={setText}
        onPick={(c) => {
          setText(`${c.name}, ${c.countryName}`);
          if (!c.cityId) return;
          api.updateMe({ homeCityId: c.cityId }).then(onSaved, (e) => setErr(errorMessage(e)));
        }}
      />
      <small className="muted">Start typing and pick a city from the list. It sets your home country and currency, and the time difference shown for each city.</small>
    </div>
  );
}

const DISMISSED = "adventure-sketch.homeCityPrompt.skipped";
const skipped = (uid: string) => {
  try {
    return localStorage.getItem(`${DISMISSED}.${uid}`) === "1";
  } catch {
    return false;
  }
};

/** Shown once after sign-in while the profile has no home city. Skippable; the app works without it. */
export function HomeCityPrompt() {
  const authed = useAuthed();
  const [needs, setNeeds] = useState<string>(); // the user id while the prompt is due
  useEffect(() => {
    if (!authed) return;
    let live = true;
    api.me().then((u) => live && setNeeds(u.needsHomeCity && !skipped(u.id) ? u.id : undefined), () => undefined);
    return () => {
      live = false;
    };
  }, [authed]);
  if (!needs) return null;
  const close = (remember: boolean) => {
    if (remember) {
      try {
        localStorage.setItem(`${DISMISSED}.${needs}`, "1");
      } catch {
        /* private mode: the prompt returns next visit */
      }
    }
    setNeeds(undefined);
  };
  return (
    <section className="card home-prompt" aria-label="Set your home city">
      <h3><House size={20} aria-hidden="true" />Where do you live?</h3>
      <p>Pick your home city so we can show the time difference to each city on your trips. You can skip this and set it later in your profile.</p>
      <HomeCityPicker onSaved={() => close(false)} />
      <button type="button" className="secondary" onClick={() => close(true)}>Skip for now</button>
    </section>
  );
}
