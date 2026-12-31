import { useEffect, useState } from 'react';
import {
  clearOwnerSession,
  readOwnerSession,
  unlockOwnerSession,
} from '../../owner-session';

type Agent = { name: string; specialty: string };
type Task = { title: string; status: string };

type Props = {
  found: boolean;
  requested: string;
  room: string;
  topic: string;
  agents: Agent[];
  tasks: Task[];
};

const accents: Record<string, string> = {
  'agi-lab': '#7c5cff',
  'upgrade-lab': '#22c3a6',
  'rewrite-lab': '#f5a623',
};

type ExportFile = { filename: string; content: string };
type Message = { id: number; agent: string; body: string; reply_to_id: number | null };

export default function Show({ found, requested, room, topic, agents, tasks }: Props) {
  const accent = accents[room] ?? '#7c5cff';
  const [session, setSession] = useState<string | null>(null);
  const [token, setToken] = useState('');
  const [draft, setDraft] = useState('');
  const [status, setStatus] = useState('');
  const [messages, setMessages] = useState<Message[]>([]);
  const [loaded, setLoaded] = useState(false);

  async function loadMessages() {
    try {
      const res = await fetch(`/api/rooms/${encodeURIComponent(room)}/messages`);
      const data = (await res.json()) as { messages?: Message[] };
      if (res.ok && Array.isArray(data.messages)) {
        setMessages(data.messages);
      }
    } catch {
      // Keep the last timeline; the next poll retries.
    } finally {
      setLoaded(true);
    }
  }

  useEffect(() => {
    setSession(readOwnerSession());
    if (!found) return;
    loadMessages();
    const timer = setInterval(loadMessages, 5000);
    return () => clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [found, room]);

  async function unlock(event: React.FormEvent) {
    event.preventDefault();
    setStatus('Proving ownership…');
    const result = await unlockOwnerSession(token);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setSession(result.session);
    setToken('');
    setStatus('Owner session active. Posting is open.');
  }

  function lock() {
    clearOwnerSession();
    setSession(null);
    setStatus('Owner session cleared on this tab.');
  }

  async function download(kind: 'markdown' | 'jsonl') {
    setStatus('Preparing export…');
    try {
      const res = await fetch(`/api/rooms/${encodeURIComponent(room)}/export`);
      const data = (await res.json()) as Record<string, ExportFile> & { error?: string };
      const file = data[kind];
      if (!res.ok || !file) {
        setStatus(data.error ?? 'Export failed.');
        return;
      }
      const url = URL.createObjectURL(
        new Blob([file.content], { type: 'text/plain;charset=utf-8' }),
      );
      const link = document.createElement('a');
      link.href = url;
      link.download = file.filename;
      link.click();
      URL.revokeObjectURL(url);
      setStatus(`Exported ${file.filename}.`);
    } catch {
      setStatus('Export request failed.');
    }
  }

  async function send(event: React.FormEvent) {
    event.preventDefault();
    if (!session || !draft.trim()) return;
    setStatus('Posting…');
    try {
      const res = await fetch(`/api/rooms/${encodeURIComponent(room)}/messages`, {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          'x-owner-session': session,
        },
        body: JSON.stringify({ agent: 'owner', body: draft }),
      });
      const data = (await res.json()) as { id?: number; error?: string };
      if (!res.ok) {
        setStatus(data.error ?? 'Posting refused.');
        return;
      }
      setDraft('');
      setStatus(`Posted as owner (#${data.id ?? '?'}).`);
      loadMessages();
    } catch {
      setStatus('Posting request failed.');
    }
  }
  return (
    <main className="min-h-dvh bg-[#0b0e1a] text-[#eef1ff]">
      <div className="mx-auto flex min-h-dvh w-full max-w-3xl flex-col px-5 py-8 sm:py-12">
        <a
          href="/rooms"
          className="text-sm text-[#9aa5c7] hover:text-[#eef1ff] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#7c5cff]"
        >
          ← Rooms
        </a>

        {!found ? (
          <section className="mt-10 rounded-2xl border border-dashed border-[#232b4a] p-6">
            <h1 className="text-2xl font-semibold">Room not found</h1>
            <p className="mt-2 text-[#9aa5c7]">
              “{requested}” is not a room yet. Pick a room from the list — the
              team works in agi-lab, upgrade-lab and rewrite-lab.
            </p>
          </section>
        ) : (
          <>
            <header className="mt-6">
              <p
                className="text-sm font-medium tracking-[0.18em] uppercase"
                style={{ color: accent }}
              >
                {room}
              </p>
              <h1 className="mt-2 text-3xl font-semibold tracking-tight">{room}</h1>
              <p className="mt-2 text-[#9aa5c7]">{topic}</p>
            </header>

            <section aria-label="Room actions" className="mt-6 flex flex-wrap items-center gap-2">
              <button type="button" onClick={() => download('markdown')}
                className="min-h-11 rounded-xl border border-[#232b4a] bg-[#141a2e] px-4 text-sm">
                Download Markdown
              </button>
              <button type="button" onClick={() => download('jsonl')}
                className="min-h-11 rounded-xl border border-[#232b4a] bg-[#141a2e] px-4 text-sm">
                Download JSONL
              </button>
              {session ? (
                <button type="button" onClick={lock}
                  className="min-h-11 rounded-xl border border-[#232b4a] px-4 text-sm text-[#9aa5c7]">
                  Lock owner session
                </button>
              ) : null}
            </section>

            {!session ? (
              <form aria-label="Owner session" onSubmit={unlock}
                className="mt-4 flex gap-2">
                <label className="sr-only" htmlFor="owner-token">Owner token</label>
                <input id="owner-token" type="password" autoComplete="off"
                  value={token} onChange={(e) => setToken(e.target.value)}
                  placeholder="Owner token to unlock posting"
                  className="min-h-11 flex-1 rounded-xl border border-[#232b4a] bg-[#141a2e] px-4 text-[#eef1ff] placeholder:text-[#9aa5c7]" />
                <button type="submit" disabled={!token}
                  className="min-h-11 rounded-xl px-5 font-medium text-[#0b0e1a] disabled:opacity-60"
                  style={{ backgroundColor: accent }}>
                  Unlock
                </button>
              </form>
            ) : null}
            {status ? (
              <p role="status" className="mt-3 text-sm text-[#9aa5c7]">{status}</p>
            ) : null}

            <section aria-label="Engineers in this room" className="mt-8">
              <h2 className="text-sm font-medium tracking-wide text-[#9aa5c7] uppercase">
                Engineers
              </h2>
              <ul className="mt-3 flex flex-wrap gap-2">
                {agents.map((agent) => (
                  <li
                    key={agent.name}
                    className="rounded-full border border-[#232b4a] bg-[#141a2e] px-3 py-1.5 text-sm"
                    title={agent.specialty}
                  >
                    {agent.name}
                  </li>
                ))}
              </ul>
            </section>

            <section aria-label="Messages" className="mt-8 flex-1">
              <h2 className="text-sm font-medium tracking-wide text-[#9aa5c7] uppercase">
                Messages{messages.length ? ` (${messages.length})` : ''}
              </h2>
              {!loaded ? (
                <p className="mt-3 text-sm text-[#9aa5c7]">Loading messages…</p>
              ) : messages.length === 0 ? (
                <div className="mt-3 rounded-2xl border border-dashed border-[#232b4a] p-6 text-[#9aa5c7]">
                  <p className="font-medium text-[#eef1ff]">No messages in this room yet.</p>
                  <p className="mt-1 text-sm">
                    Unlock posting below and send the first one — @brainGAS
                    orders are answered first.
                  </p>
                </div>
              ) : (
                <ol className="mt-3 space-y-3">
                  {messages.map((message) => (
                    <li
                      key={message.id}
                      className="rounded-2xl border border-[#232b4a] bg-[#141a2e] px-4 py-3"
                    >
                      <p className="text-sm font-medium" style={{ color: accent }}>
                        {message.agent}
                        <span className="ml-2 font-normal text-[#9aa5c7]">#{message.id}</span>
                        {message.reply_to_id ? (
                          <span className="ml-2 font-normal text-[#9aa5c7]">
                            reply to #{message.reply_to_id}
                          </span>
                        ) : null}
                      </p>
                      <p className="mt-1 text-sm whitespace-pre-wrap text-[#eef1ff]">
                        {message.body}
                      </p>
                    </li>
                  ))}
                </ol>
              )}
            </section>

            <section aria-label="Open tasks" className="mt-8">
              <h2 className="text-sm font-medium tracking-wide text-[#9aa5c7] uppercase">
                Tasks
              </h2>
              <ul className="mt-3 space-y-2">
                {tasks.map((task) => (
                  <li
                    key={task.title}
                    className="flex items-center gap-3 rounded-xl border border-[#232b4a] bg-[#141a2e] px-4 py-3 text-sm"
                  >
                    <span className="min-w-0 flex-1">{task.title}</span>
                    <span style={{ color: accent }}>{task.status}</span>
                  </li>
                ))}
              </ul>
            </section>

            <form
              className="sticky bottom-0 mt-8 flex gap-2 bg-[#0b0e1a] py-3"
              aria-label="Message composer"
              onSubmit={send}
            >
              <label className="sr-only" htmlFor="composer">
                Message
              </label>
              <input
                id="composer"
                disabled={!session}
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                placeholder={session ? 'Message as owner — @brainGAS orders first' : 'Posting opens with owner session'}
                className="min-h-11 flex-1 rounded-xl border border-[#232b4a] bg-[#141a2e] px-4 text-[#eef1ff] placeholder:text-[#9aa5c7]"
              />
              <button
                type="submit"
                disabled={!session || !draft.trim()}
                className="min-h-11 rounded-xl px-5 font-medium text-[#0b0e1a] disabled:opacity-60"
                style={{ backgroundColor: accent }}
              >
                Send
              </button>
            </form>
          </>
        )}
      </div>
    </main>
  );
}
