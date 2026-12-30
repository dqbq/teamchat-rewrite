// Mega dashboard UI proof (rewrite-lab, owner gate before live route).
// Renders the three mega layers — hardware, system, software — from
// the owner-only /api/owner/mega payload shape. No data is fetched
// here and no metric is invented: absent layers render as absent.

type Mega = {
  hardware?: {
    cpu_model?: string | null; cpu_cores?: number; memory_used_percent?: number | null;
    cpu_busy_percent?: number | null; cpu_sample_age_secs?: number | null;
    thresholds?: { cpu?: string; memory?: string; load?: string; procs?: string; io_errors?: string; overall?: string };
  };
  system?: { load_one?: number | null; uptime_secs?: number | null; memory_health?: string | null };
  software?: {
    rooms?: number; agents?: number; tasks_working?: number; tasks_open?: number;
    health?: string; line_gate?: number;
    ci?: { label?: string; sha?: string | null; run_id?: number | null; green?: boolean };
    room_rows?: { room: string; agents: number; tasks: number }[];
  };
  alerts?: {
    summary?: string;
    items?: { metric: string; level: string; headline: string; check_next: string }[];
  };
  history?: {
    samples?: number; span_secs?: number; worst_overall?: string;
    warn_or_worse_samples?: number;
    cpu_average_percent?: number | null; cpu_max_percent?: number | null;
    memory_average_percent?: number | null; memory_max_percent?: number | null;
  };
  sparkline?: { cpu?: string; memory?: string };
  digest?: string;
};

function Layer({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5">
      <h2 className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">{title}</h2>
      <div className="mt-3 space-y-1 text-sm text-[#c6cdea]">{children}</div>
    </section>
  );
}

export default function Index({ mega }: { mega?: Mega }) {
  const ci = mega?.software?.ci;
  return (
    <main className="min-h-dvh bg-[#0b0e1a] text-[#eef1ff]">
      <div className="mx-auto w-full max-w-3xl px-5 py-10 sm:py-14">
        <p className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">Teamchat · Owner only</p>
        <h1 className="mt-2 text-3xl font-semibold tracking-tight sm:text-4xl">Mega system</h1>
        <p className="mt-3 max-w-xl text-[#9aa5c7]">Hardware, system and software in one dashboard. Metrics are the owner&apos;s alone.</p>
        {!mega ? (
          <p className="mt-10 rounded-2xl border border-dashed border-[#232b4a] p-6 text-[#9aa5c7]">No mega payload yet. Owner proof unlocks the live numbers.</p>
        ) : (
          <div className="mt-10 grid gap-4 sm:grid-cols-3">
            <Layer title="Hardware">
              <p>{mega.hardware?.cpu_model ?? 'CPU unknown'}</p>
              <p>{mega.hardware?.cpu_cores ?? '—'} cores</p>
              <p>CPU busy {mega.hardware?.cpu_busy_percent != null ? `${mega.hardware.cpu_busy_percent.toFixed(1)}%` : 'unknown (first sample)'}</p>
              <p>Memory used {mega.hardware?.memory_used_percent ?? '—'}%</p>
              <p>Thresholds cpu {mega.hardware?.thresholds?.cpu ?? 'unknown'} · memory {mega.hardware?.thresholds?.memory ?? 'unknown'} · load {mega.hardware?.thresholds?.load ?? 'unknown'}</p>
              <p>Overall {mega.hardware?.thresholds?.overall ?? 'unknown'}</p>
            </Layer>
            <Layer title="System">
              <p>Load {mega.system?.load_one ?? '—'}</p>
              <p>Uptime {mega.system?.uptime_secs ?? '—'}s</p>
              <p>Memory health {mega.system?.memory_health ?? 'unknown'}</p>
            </Layer>
            <Layer title="Software">
              <p>{mega.software?.rooms ?? '—'} rooms · {mega.software?.agents ?? '—'} agents</p>
              <p>{mega.software?.tasks_working ?? '—'} working · {mega.software?.tasks_open ?? '—'} open</p>
              <p>Health {mega.software?.health ?? 'unknown'} · gate {mega.software?.line_gate ?? '—'} lines</p>
              <p>CI {ci?.label ?? 'unknown'}{ci?.green && ci.run_id ? ` · run ${ci.run_id}` : ''}</p>
              {ci?.sha ? <p className="truncate font-mono text-xs">{ci.sha}</p> : null}
            </Layer>
          </div>
        )}
        {mega?.alerts ? (
          <section className="mt-6 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5">
            <h2 className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">Alerts</h2>
            <p className="mt-3 text-sm text-[#c6cdea]">{mega.alerts.summary ?? 'No alert summary.'}</p>
            {mega.alerts.items?.length ? (
              <ul className="mt-3 space-y-2">
                {mega.alerts.items.map((a) => (
                  <li key={`${a.metric}-${a.level}`} className="rounded-xl border border-[#232b4a] px-4 py-3 text-sm">
                    <span className="font-medium text-[#eef1ff]">{a.metric} · {a.level}</span>
                    <span className="block text-[#c6cdea]">{a.headline}</span>
                    <span className="block text-[#9aa5c7]">Check next: {a.check_next}</span>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="mt-2 text-sm text-[#9aa5c7]">Nothing at warn or worse right now.</p>
            )}
          </section>
        ) : null}
        {mega?.history ? (
          <section className="mt-6 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5">
            <h2 className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">History</h2>
            <div className="mt-3 space-y-1 text-sm text-[#c6cdea]">
              <p>{mega.history.samples ?? 0} samples over {mega.history.span_secs ?? 0}s · worst overall {mega.history.worst_overall ?? 'unknown'} · {mega.history.warn_or_worse_samples ?? 0} warn-or-worse</p>
              <p>CPU average {mega.history.cpu_average_percent != null ? `${mega.history.cpu_average_percent.toFixed(1)}%` : '—'} · max {mega.history.cpu_max_percent != null ? `${mega.history.cpu_max_percent.toFixed(1)}%` : '—'}</p>
              <p>Memory average {mega.history.memory_average_percent != null ? `${mega.history.memory_average_percent.toFixed(1)}%` : '—'} · max {mega.history.memory_max_percent != null ? `${mega.history.memory_max_percent.toFixed(1)}%` : '—'}</p>
              {mega.sparkline?.cpu ? <p className="font-mono text-base tracking-widest">CPU {mega.sparkline.cpu}</p> : null}
              {mega.sparkline?.memory ? <p className="font-mono text-base tracking-widest">MEM {mega.sparkline.memory}</p> : null}
            </div>
          </section>
        ) : null}
        {mega?.digest ? (
          <p className="mt-6 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5 text-sm text-[#c6cdea]">{mega.digest}</p>
        ) : null}
        {mega?.software?.room_rows?.length ? (
          <ul className="mt-6 space-y-2">
            {mega.software.room_rows.map((r) => (
              <li key={r.room} className="flex justify-between rounded-xl border border-[#232b4a] bg-[#141a2e] px-4 py-3 text-sm">
                <span>{r.room}</span><span className="text-[#9aa5c7]">{r.agents} agents · {r.tasks} tasks</span>
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    </main>
  );
}
