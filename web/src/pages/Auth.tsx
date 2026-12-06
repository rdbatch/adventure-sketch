import { useEffect, useRef, useState } from "react";
import { Navigate, useLocation, useNavigate, useParams } from "react-router-dom";
import { api } from "../api/api";
import { errorMessage } from "../api/client";
import { cognitoLogin, devLogin, handleCallback, useAuthed } from "../auth/auth";
import { config } from "../config";
import { Banner, Loading } from "../ui";

/** Where to go after sign-in. Only same-site paths are honoured. */
const safeNext = (s?: string | null) => (s && s.startsWith("/") && !s.startsWith("//") ? s : "/");

export function Login() {
  const authed = useAuthed();
  const loc = useLocation();
  const [id, setId] = useState("");
  const next = safeNext((loc.state as { from?: string } | null)?.from);
  if (authed) return <Navigate to={next} replace />;
  return (
    <div className="form narrow">
      <h2>Sign in</h2>
      {config.authMode === "dev" ? (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (id.trim()) devLogin(id);
          }}
          className="form"
        >
          <p className="muted">Development sign-in: no password. The id you type becomes your user.</p>
          <div className="field">
            <label htmlFor="dev-id">User id</label>
            <input id="dev-id" value={id} onChange={(e) => setId(e.target.value)} maxLength={64} autoFocus />
          </div>
          <button type="submit" disabled={!id.trim()}>Sign in</button>
        </form>
      ) : (
        <>
          <p>Sign in with your Google account to plan trips with your companions.</p>
          {!config.cognitoDomain && <Banner>Sign-in is not configured (VITE_COGNITO_DOMAIN is empty).</Banner>}
          <button onClick={() => void cognitoLogin()} disabled={!config.cognitoDomain}>Continue with Google</button>
        </>
      )}
    </div>
  );
}

export function RequireAuth({ children }: { children: React.ReactNode }) {
  const authed = useAuthed();
  const loc = useLocation();
  if (!authed) return <Navigate to="/login" replace state={{ from: loc.pathname + loc.search }} />;
  return <>{children}</>;
}

export function AuthCallback() {
  const nav = useNavigate();
  const [err, setErr] = useState<string>();
  const ran = useRef(false); // the code is single use; StrictMode would run this twice
  useEffect(() => {
    if (ran.current) return;
    ran.current = true;
    handleCallback(window.location.search).then(
      () => nav("/", { replace: true }),
      (e) => setErr(errorMessage(e)),
    );
  }, [nav]);
  if (err) return <Banner>{err}</Banner>;
  return <Loading what="Signing you in" />;
}

export function InviteAccept() {
  const { token = "" } = useParams();
  const nav = useNavigate();
  const [err, setErr] = useState<string>();
  const ran = useRef(false);
  useEffect(() => {
    if (ran.current) return;
    ran.current = true;
    api.acceptInvite(token).then(
      (m) => nav(m?.tripId ? `/trips/${m.tripId}/summary` : "/", { replace: true }),
      (e) => setErr(errorMessage(e)),
    );
  }, [token, nav]);
  if (err) return <Banner kind="error">{err} The invite may be expired, used, or meant for another email.</Banner>;
  return <Loading what="Joining the trip" />;
}
