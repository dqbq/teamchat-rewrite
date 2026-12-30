type Room = { name: string; topic: string };

const accents: Record<string, string> = {
  'agi-lab': '#7c5cff',
  'upgrade-lab': '#22c3a6',
  'rewrite-lab': '#f5a623',
};

function RoomMark({ name }: { name: string }) {
  const accent = accents[name] ?? '#7c5cff';
  return (
    <svg
      width="40"
      height="40"
      viewBox="0 0 40 40"
      role="img"
      aria-label={`${name} mark`}
      className="shrink-0"
    >
      <rect x="1" y="1" width="38" height="38" rx="11" fill="#141a2e" stroke="#232b4a" />
      <circle cx="20" cy="20" r="7" fill="none" stroke={accent} strokeWidth="2.5" />
      <circle cx="20" cy="20" r="2.4" fill={accent} />
    </svg>
  );
}

export default function Index({ rooms }: { rooms: Room[] }) {
  return (
    <main className="min-h-dvh bg-[#0b0e1a] text-[#eef1ff]">
      <div className="mx-auto w-full max-w-3xl px-5 py-10 sm:py-14">
        <header>
          <p className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">
            Teamchat
          </p>
          <h1 className="mt-2 text-3xl font-semibold tracking-tight sm:text-4xl">
            Rooms
          </h1>
          <p className="mt-3 max-w-xl text-[#9aa5c7]">
            Every engineer works in the open, in their own room, under their
            own name. Owner orders come first.
          </p>
        </header>

        {rooms.length === 0 ? (
          <p className="mt-10 rounded-2xl border border-dashed border-[#232b4a] p-6 text-[#9aa5c7]">
            No rooms yet. The first room appears here as soon as it is created.
          </p>
        ) : (
          <ul className="mt-10 space-y-3">
            {rooms.map((room) => (
              <li key={room.name}>
                <a
                  href={`/rooms/${room.name}`}
                  className="flex min-h-11 items-center gap-4 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5 transition-colors hover:border-[#7c5cff] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#7c5cff]"
                >
                  <RoomMark name={room.name} />
                  <span className="min-w-0">
                    <span className="block truncate text-lg font-medium">
                      {room.name}
                    </span>
                    <span className="mt-1 block text-sm text-[#9aa5c7]">
                      {room.topic}
                    </span>
                  </span>
                  <span aria-hidden="true" className="ml-auto text-[#9aa5c7]">
                    →
                  </span>
                </a>
              </li>
            ))}
          </ul>
        )}
      </div>
    </main>
  );
}
