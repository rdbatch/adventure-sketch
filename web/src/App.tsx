import { useEffect } from "react";
import { Link, Outlet, Route, Routes, useLocation } from "react-router-dom";
import { recordPage } from "./rum";
import { logout, useAuthed } from "./auth/auth";
import { AuthCallback, InviteAccept, Login, RequireAuth } from "./pages/Auth";
import { HomeCityPrompt } from "./HomeCity";
import { BriefingPage } from "./trip/Briefing";
import { Profile } from "./pages/Profile";
import { Shared } from "./pages/Shared";
import { TripPage } from "./pages/TripPage";
import { CreateTrip, TripList } from "./pages/Trips";

function Layout() {
  const authed = useAuthed();
  return (
    <>
      <a className="skip" href="#main">Skip to content</a>
      <header className="top">
        <Link to="/" className="brand">Adventure Sketch</Link>
        {authed && (
          <nav aria-label="Main" className="row">
            <Link to="/">Trips</Link>
            <Link to="/profile">Profile</Link>
            <button className="secondary small" onClick={logout}>Sign out</button>
          </nav>
        )}
      </header>
      <main id="main">
        <HomeCityPrompt />
        <Outlet />
      </main>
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
      <Route path="/s/:token" element={<main id="main"><Shared /></main>} />
      <Route element={<Layout />}>
        <Route path="/login" element={<Login />} />
        <Route path="/auth/callback" element={<AuthCallback />} />
        <Route path="/invite/:token" element={<RequireAuth><InviteAccept /></RequireAuth>} />
        <Route path="/" element={<RequireAuth><TripList /></RequireAuth>} />
        <Route path="/trips/new" element={<RequireAuth><CreateTrip /></RequireAuth>} />
        <Route path="/trips/:tripId/stops/:stopId/briefing" element={<RequireAuth><BriefingPage /></RequireAuth>} />
        <Route path="/trips/:tripId/:tab?" element={<RequireAuth><TripPage /></RequireAuth>} />
        <Route path="/profile" element={<RequireAuth><Profile /></RequireAuth>} />
        <Route path="*" element={<p className="empty">Page not found. <Link to="/">Go to your trips</Link></p>} />
      </Route>
    </Routes>
    </>
  );
}
