import { useEffect } from "react";
import { Link, NavLink, Outlet, Route, Routes, useLocation } from "react-router-dom";
import { LogOut, Map as MapIcon, UserRound } from "lucide-react";
import { recordPage } from "./rum";
import { ThemeMenu } from "./theme";
import { logout, useAuthed } from "./auth/auth";
import { AuthCallback, InviteAccept, Login, RequireAuth } from "./pages/Auth";
import { HomeCityPrompt } from "./HomeCity";
import { BriefingPage } from "./trip/Briefing";
import { Privacy } from "./pages/Privacy";
import { Profile } from "./pages/Profile";
import { Shared } from "./pages/Shared";
import { TripPage } from "./pages/TripPage";
import { CreateTrip, TripList } from "./pages/Trips";

/** The brand mark: mountains in a rounded tile, like the favicon. */
export function BrandMark() {
  return (
    <span className="brand-mark" aria-hidden="true">
      <svg viewBox="0 0 64 64"><path d="M8 50 24 20l11 17 7-11 14 24z" fill="#fff" /></svg>
    </span>
  );
}

function Layout() {
  const authed = useAuthed();
  const { pathname } = useLocation();
  const onTrips = pathname === "/" || pathname.startsWith("/trips");
  return (
    <>
      <a className="skip" href="#main">Skip to content</a>
      <header className="top">
        <Link to="/" className="brand"><BrandMark /><span className="brand-text">Adventure Sketch</span></Link>
        {!authed && <ThemeMenu />}
        {authed && (
          <nav aria-label="Main" className="mainnav">
            <NavLink to="/" className={`navlink${onTrips ? " active" : ""}`} end><MapIcon size={17} aria-hidden="true" /><span className="label">Trips</span></NavLink>
            <NavLink to="/profile" className={({ isActive }) => `navlink${isActive ? " active" : ""}`}><UserRound size={17} aria-hidden="true" /><span className="label">Profile</span></NavLink>
            <ThemeMenu />
            <button className="icon-btn" onClick={logout} aria-label="Sign out" data-tip="Sign out"><LogOut size={17} aria-hidden="true" /></button>
          </nav>
        )}
      </header>
      <main id="main">
        <HomeCityPrompt />
        <Outlet />
      </main>
      <footer className="site-foot"><Link to="/privacy">Privacy policy</Link></footer>
    </>
  );
}

/** Reports each page view as a route template (/s/:token), never the real path. */
function PageViews() {
  const { pathname } = useLocation();
  useEffect(() => recordPage(pathname), [pathname]);
  return null;
}

export default function App() {
  return (
    <>
    <PageViews />
    <Routes>
      {/* Public: no login, no app chrome. */}
      <Route path="/s/:token" element={<><header className="top"><span className="brand"><BrandMark /><span className="brand-text">Adventure Sketch</span></span><ThemeMenu /></header><main id="main"><Shared /></main></>} />
      <Route element={<Layout />}>
        <Route path="/login" element={<Login />} />
        <Route path="/privacy" element={<Privacy />} />
        <Route path="/auth/callback" element={<AuthCallback />} />
        <Route path="/invite/:token" element={<RequireAuth><InviteAccept /></RequireAuth>} />
        <Route path="/" element={<RequireAuth><TripList /></RequireAuth>} />
        <Route path="/trips/new" element={<RequireAuth><CreateTrip /></RequireAuth>} />
        <Route path="/trips/:tripId/stops/:stopId/briefing" element={<RequireAuth><BriefingPage /></RequireAuth>} />
        <Route path="/trips/:tripId/:tab?" element={<RequireAuth><TripPage /></RequireAuth>} />
        <Route path="/profile" element={<RequireAuth><Profile /></RequireAuth>} />
        <Route path="*" element={<div className="card empty-state"><h3>Page not found</h3><p className="muted">This page does not exist. <Link to="/">Go to your trips</Link></p></div>} />
      </Route>
    </Routes>
    </>
  );
}
