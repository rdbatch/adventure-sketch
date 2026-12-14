import type { ReactNode } from "react";

/**
 * Pictograms of IEC socket styles, drawn as the socket face: the holes a plug goes into and any
 * earth contact. Shapes use the theme's CSS variables so they work in light and dark mode.
 * Letters follow IEC World Plugs (https://www.iec.ch/world-plugs), as does the data in facts.rs.
 */

type HoleProps = { fill: string; stroke: string; strokeWidth: number };
const hole: HoleProps = { fill: "var(--surface-3)", stroke: "var(--line-strong)", strokeWidth: 1.3 };
const contact = { fill: "var(--fg-2)" };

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

/** A protruding earth contact in the socket (types E, F and K). */
function Pin({ cx, cy, r = 3 }: { cx: number; cy: number; r?: number }) {
  return <circle cx={cx} cy={cy} r={r} {...contact} />;
}

const SOCKETS: Record<string, { style: string; holes: ReactNode }> = {
  A: {
    style: "two flat parallel slots",
    holes: <><Slot x={14.5} y={15} w={4.5} h={18} /><Slot x={29} y={15} w={4.5} h={18} /></>,
  },
  B: {
    style: "two flat slots and a round earth hole",
    holes: <><Slot x={13} y={11} h={16} /><Slot x={31} y={11} h={16} /><Round cx={24} cy={33} /></>,
  },
  C: {
    style: "two round holes",
    holes: <><Round cx={16} cy={24} r={3.8} /><Round cx={32} cy={24} r={3.8} /></>,
  },
  D: {
    style: "three round holes in a triangle",
    holes: <><Round cx={24} cy={14} r={4} /><Round cx={13.5} cy={32} r={3.2} /><Round cx={34.5} cy={32} r={3.2} /></>,
  },
  E: {
    style: "two round holes and an earth pin above them",
    holes: <><Round cx={15} cy={28} /><Round cx={33} cy={28} /><Pin cx={24} cy={17} r={3.4} /></>,
  },
  F: {
    style: "two round holes with earth clips",
    holes: (
      <>
        <circle cx={24} cy={24} r={17} fill="var(--surface-2)" stroke="var(--line-strong)" strokeWidth={1.3} />
        <Round cx={16.5} cy={24} /><Round cx={31.5} cy={24} />
        <rect x={20} y={6.5} width={8} height={3.5} rx={1.75} {...contact} />
        <rect x={20} y={38} width={8} height={3.5} rx={1.75} {...contact} />
      </>
    ),
  },
  G: {
    style: "three rectangular holes",
    holes: <><Slot x={22} y={9} h={10} /><Slot x={9} y={30} w={10} h={4.5} /><Slot x={29} y={30} w={10} h={4.5} /></>,
  },
  H: {
    style: "two round holes above and an earth hole below, in a Y",
    holes: <><Round cx={16} cy={18} /><Round cx={32} cy={18} /><Round cx={24} cy={33} /></>,
  },
  I: {
    style: "two flat slots leaning together in an upside-down V, and an earth slot below",
    holes: <><Slot x={14} y={11} rotate={30} /><Slot x={30} y={11} rotate={-30} /><Slot x={22} y={29} h={10} /></>,
  },
  J: {
    style: "two round holes and a centred earth hole 5 mm above them",
    holes: <><Round cx={15} cy={29} /><Round cx={33} cy={29} /><Round cx={24} cy={24.3} r={3} /></>,
  },
  K: {
    style: "two round holes and a D-shaped earth hole below them",
    holes: <><Round cx={15} cy={20} /><Round cx={33} cy={20} /><path d="M21 26 H27 V35 A3 3 0 0 1 21 35 Z" {...hole} /></>,
  },
  L: {
    style: "three round holes in a row",
    holes: <><Round cx={10} cy={24} /><Round cx={24} cy={24} r={2.8} /><Round cx={38} cy={24} /></>,
  },
  M: {
    style: "three large round holes in a wide triangle",
    holes: <><Round cx={24} cy={12} r={5} /><Round cx={10.5} cy={33} r={4} /><Round cx={37.5} cy={33} r={4} /></>,
  },
  N: {
    style: "three round holes with a slightly raised earth hole in the centre",
    holes: <><Round cx={14} cy={31} /><Round cx={34} cy={31} /><Round cx={24} cy={27.8} r={3.2} /></>,
  },
  O: {
    style: "Thai hybrid socket with two round holes and an earth hole",
    holes: <><Round cx={14} cy={31} /><Round cx={34} cy={31} /><Round cx={24} cy={18.5} r={3.2} /><Round cx={24} cy={24} r={1.4} /></>,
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