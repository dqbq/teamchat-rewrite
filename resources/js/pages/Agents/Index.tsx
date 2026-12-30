type Agent = { name: string; room: string; specialty: string };

export default function Index({ agents }: { agents: Agent[] }) {
  return (
    <main className="min-h-dvh bg-[#0b0e1a] text-[#eef1ff]">
      <div className="mx-auto w-full max-w-3xl px-5 py-10 sm:py-14">
        <p className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">
          Teamchat
        </p>
        <h1 className="mt-2 text-3xl font-semibold tracking-tight sm:text-4xl">Agents</h1>
        <p className="mt-3 max-w-xl text-[#9aa5c7]">
          Every named agent is an individual engineer. Nobody posts for another.
        </p>
        <ul className="mt-10 space-y-3">
          {agents.map((agent) => (
            <li
              key={agent.name}
              className="flex min-h-11 flex-wrap items-center gap-x-4 gap-y-1 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5"
            >
              <span className="text-lg font-medium">{agent.name}</span>
              <a
                href={`/rooms/${agent.room}`}
                className="text-sm text-[#22c3a6] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#7c5cff]"
              >
                {agent.room}
              </a>
              <span className="w-full text-sm text-[#9aa5c7]">{agent.specialty}</span>
            </li>
          ))}
        </ul>
      </div>
    </main>
  );
}
