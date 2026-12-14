import type { ReactNode } from "react";

/**
 * Pictograms of IEC socket styles, drawn as the socket face: the holes a plug goes into and any
 * earth contact. Shapes use the theme's CSS variables so they work in light and dark mode.
 * Letters follow IEC World Plugs (https://www.iec.ch/world-plugs), as does the data in facts.rs.
 */

type HoleProps = { fill: string; stroke: string; strokeWidth: number };
const hole: HoleProps = { fill: "var(--surface-3)", stroke: "var(--line-strong)", strokeWidth: 1.3 };
const contact = { fill: "var(--fg-2)" };
const recess = { fill: "var(--surface-2)", stroke: "var(--line-strong)", strokeWidth: 1.3 };

function Slot({ x, y, w = 4, h = 10, rotate }: { x: number; y: number; w?: number; h?: number; rotate?: number }) {
  return (
    <rect
      x={x}
      y={y}
      width={w}
      height={h}
      rx={Math.min(w, h) / 2}
      transform={rotate ? `rotate(${rotate} ${x + w / 2} ${y + h / 2})` : undefined}
      {...hole}
    />
  );
}

function Round({ cx, cy, r = 3.4 }: { cx: number; cy: number; r?: number }) {
  return <circle cx={cx} cy={cy} r={r} {...hole} />;
}

/** A protruding earth contact in the socket (type E). */
function Pin({ cx, cy, r = 3 }: { cx: number; cy: number; r?: number }) {
  return <circle cx={cx} cy={cy} r={r} {...contact} />;
}

/** The round recess of types E, F, H and K. */
function RoundRecess() {
  return <circle cx={24} cy={24} r={17} {...recess} />;
}

/** The elongated hexagonal recess of types J and N. */
function HexRecess() {
  return <polygon points="6,24 14.7,14.7 33.3,14.7 42,24 33.3,33.3 14.7,33.3" strokeLinejoin="round" {...recess} />;
}

const SOCKETS: Record<string, { style: string; holes: ReactNode }> = {
  A: {
    style: "two flat parallel slots",
    holes: <><Slot x={13.2} y={18} w={3.6} h={12} /><Slot x={31.2} y={18} w={3.6} h={12} /></>,
  },
  B: {
    style: "two flat slots and a round earth hole below them",
    holes: <><Slot x={13.2} y={11} w={3.6} h={12} /><Slot x={31.2} y={11} w={3.6} h={12} /><Round cx={24} cy={32} r={3.2} /></>,
  },
  C: {
    style: "two round holes",
    holes: <><Round cx={16} cy={24} r={3.8} /><Round cx={32} cy={24} r={3.8} /></>,
  },
  D: {
    style: "three round holes in a triangle",
    holes: <><Round cx={24} cy={12} r={3.8} /><Round cx={13.5} cy={34} r={3} /><Round cx={34.5} cy={34} r={3} /></>,
  },
  E: {
    style: "round recess with two round holes and an earth pin above them",
    holes: (
      <>
        <RoundRecess />
        <Round cx={16.5} cy={26} /><Round cx={31.5} cy={26} />
        <Pin cx={24} cy={16.5} r={2.8} />
      </>
    ),
  },
  F: {
    style: "round recess with two round holes and earth clips",
    holes: (
      <>
        <RoundRecess />
        <Round cx={16.5} cy={24} /><Round cx={31.5} cy={24} />
        <rect x={20} y={6.5} width={8} height={3.5} rx={1.75} {...contact} />
        <rect x={20} y={38} width={8} height={3.5} rx={1.75} {...contact} />
      </>
    ),
  },
  G: {
    style: "three rectangular holes",
    holes: <><Slot x={21.25} y={9} w={5.5} h={10} /><Slot x={9} y={31.25} w={10} h={5.5} /><Slot x={29} y={31.25} w={10} h={5.5} /></>,
  },
  H: {
    style: "round recess with two round holes above and an earth hole below",
    holes: <><RoundRecess /><Round cx={16} cy={20.5} /><Round cx={32} cy={20.5} /><Round cx={24} cy={29.5} /></>,
  },
  I: {
    style: "two flat slots leaning together in an upside-down V, and an earth slot below",
    holes: <><Slot x={14} y={11} rotate={30} /><Slot x={30} y={11} rotate={-30} /><Slot x={22} y={29} h={10} /></>,
  },
  J: {
    style: "hexagonal recess with two round holes and an earth hole below them",
    holes: <><HexRecess /><Round cx={15.5} cy={22.5} /><Round cx={32.5} cy={22.5} /><Round cx={24} cy={27.2} r={3} /></>,
  },
  K: {
    style: "round recess with two round holes and a half-round earth hole below them",
    holes: <><RoundRecess /><Round cx={16.5} cy={19} /><Round cx={31.5} cy={19} /><path d="M20 29.5 H28 A4 4 0 0 1 20 29.5 Z" {...hole} /></>,
  },
  L: {
    style: "three round holes in a row",
    holes: <><Round cx={10} cy={24} /><Round cx={24} cy={24} /><Round cx={38} cy={24} /></>,
  },
  M: {
    style: "three large round holes in a wide triangle",
    holes: <><Round cx={24} cy={12.5} r={4.6} /><Round cx={12} cy={35.5} r={3.8} /><Round cx={36} cy={35.5} r={3.8} /></>,
  },
  N: {
    style: "hexagonal recess with two round holes and an earth hole slightly above them",
    holes: <><HexRecess /><Round cx={15} cy={25.5} /><Round cx={33} cy={25.5} /><Round cx={24} cy={22.5} r={3} /></>,
  },
  O: {
    style: "three round holes, the earth hole above the other two",
    holes: <><Round cx={14} cy={31} /><Round cx={34} cy={31} /><Round cx={24} cy={18.5} /></>,
  },
};

export function PlugTypeIcon({ type, size = 44 }: { type: string; size?: number }) {
  const t = type.trim().toUpperCase();
  const socket = SOCKETS[t];
  if (!socket) return null;
  return (
    <svg
      className="plug-icon"
      viewBox="0 0 48 48"
      width={size}
      height={size}
      role="img"
      aria-label={`Type ${t} socket: ${socket.style}`}
    >
      <rect x={3} y={3} width={42} height={42} rx={10} fill="var(--surface)" stroke="var(--line-strong)" strokeWidth={1.5} />
      {socket.holes}
    </svg>
  );
}
