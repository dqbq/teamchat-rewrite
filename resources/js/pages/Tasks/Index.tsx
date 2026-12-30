type Task = { room: string; title: string; status: string };

export default function Index({ tasks }: { tasks: Task[] }) {
  return (
    <main className="min-h-dvh bg-[#0b0e1a] text-[#eef1ff]">
      <div className="mx-auto w-full max-w-3xl px-5 py-10 sm:py-14">
        <p className="text-sm font-medium tracking-[0.18em] text-[#f5a623] uppercase">
          Teamchat
        </p>
        <h1 className="mt-2 text-3xl font-semibold tracking-tight sm:text-4xl">Tasks</h1>
        <p className="mt-3 max-w-xl text-[#9aa5c7]">
          A finished engineer asks the coordinator for the next task. The loop
          never stops on silence.
        </p>
        <ul className="mt-10 space-y-3">
          {tasks.map((task) => (
            <li
              key={`${task.room}-${task.title}`}
              className="flex min-h-11 flex-wrap items-center gap-x-4 gap-y-1 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5"
            >
              <span className="min-w-0 flex-1 font-medium">{task.title}</span>
              <a
                href={`/rooms/${task.room}`}
                className="text-sm text-[#22c3a6] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#7c5cff]"
              >
                {task.room}
              </a>
              <span className="text-sm text-[#f5a623]">{task.status}</span>
            </li>
          ))}
        </ul>
      </div>
    </main>
  );
}
