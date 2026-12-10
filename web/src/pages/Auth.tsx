import { useEffect, useRef, useState } from "react";
import { Navigate, useLocation, useNavigate, useParams } from "react-router-dom";
import { api } from "../api/api";
import { errorMessage } from "../api/client";
import { cognitoLogin, devLogin, handleCallback, useAuthed } from "../auth/auth";
import { config } from "../config";
import { Banner, Loading } from "../ui";
import { BedDouble, Compass, Share2, Users } from "lucide-react";

/** Where to go after sign-in. Only same-site paths are honoured. */
const safeNext = (s?: string | null) => (s && s.startsWith("/") && !s.startsWith("//") ? s : "/");

export function Login() {
  const authed = useAuthed();
  const loc = useLocation();
  const [id, setId] = useState("");
  const next = safeNext((loc.state as { from?: string } | null)?.from);
  if (authed) return <Navigate to={next} replace />;
  return (
    <div className="login fade-in">
    <div className="panel login-card">
      <div className="art" aria-hidden="true"><Compass size={36} strokeWidth={1.6} /></div>
      <h2>Sign in</h2>
      <p className="lede">Plan trips together, keep the key facts close, and share your itinerary.</p>
      {config.authMode === "dev" ? (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (id.trim()) devLogin(id);
          }}
          className="form"
        >
          <p className="muted"><small>Development sign-in: no password. The id you type becomes your user.</small></p>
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
          <button className="google-btn" onClick={() => void cognitoLogin()} disabled={!config.cognitoDomain}><GoogleG />Continue with Google</button>
        </>
      )}
      <ul className="features">
        <li><Users size={18} aria-hidden="true" />Edit the plan with your travel companions</li>
        <li><BedDouble size={18} aria-hidden="true" />Cities, stays, travel and every day in one place</li>
        <li><Share2 size={18} aria-hidden="true" />Share a read-only view with anyone</li>
      </ul>
    </div>
    </div>
  );
}

/** Google's "G" mark for the sign-in button. */
function GoogleG() {
  return (
    <svg width="18" height="18" viewBox="0 0 48 48" aria-hidden="true">
      <path fill="#EA4335" d="M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5z" />
      <path fill="#4285F4" d="M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.58 2.96-2.26 5.48-4.78 7.18l7.73 6c4.51-4.18 7.09-10.36 7.09-17.65z" />
      <path fill="#FBBC05" d="M10.53 28.59c-.48-1.45-.76-2.99-.76-4.59s.27-3.14.76-4.59l-7.98-6.19C.92 16.46 0 20.12 0 24c0 3.88.92 7.54 2.56 10.78l7.97-6.19z" />
      <path fill="#34A853" d="M24 48c6.48 0 11.93-2.13 15.89-5.81l-7.73-6c-2.15 1.45-4.92 2.3-8.16 2.3-6.26 0-11.57-4.22-13.47-9.91l-7.98 6.19C6.51 42.62 14.62 48 24 48z" />
    </svg>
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
