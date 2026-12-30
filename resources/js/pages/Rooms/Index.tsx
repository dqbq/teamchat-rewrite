type Room = { name: string; topic: string };

export default function Index({ rooms }: { rooms: Room[] }) {
  return (
    <main className="min-h-dvh bg-[#0b0e1a] text-[#eef1ff]">
      <div className="mx-auto max-w-3xl px-5 py-10">
        <h1 className="text-3xl font-semibold tracking-tight">Teamchat</h1>
        <p className="mt-2 text-[#9aa5c7]">Rooms</p>
        <div className="mt-8 space-y-3">
          {rooms.map((room) => (
            <a
              key={room.name}
              href={`/rooms/${room.name}`}
              className="block min-h-11 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5 focus-visible:outline-2 focus-visible:outline-[#7c5cff]"
            >
              <span className="text-lg font-medium">{room.name}</span>
              <span className="mt-1 block text-[#9aa5c7]">{room.topic}</span>
            </a>
          ))}
        </div>
      </div>
    </main>
  );
}
