<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<title>Teamchat</title>
<style>
:root{--bg:#0b0e1a;--surface:#141a2e;--text:#eef1ff;--muted:#9aa5c7;--accent:#7c5cff;--radius:16px}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:16px/1.5 system-ui,sans-serif;min-height:100dvh}
main{max-width:880px;margin:0 auto;padding:32px 20px}
h1{font-size:32px;letter-spacing:-.02em;margin:0 0 8px}.sub{color:var(--muted);margin:0 0 28px}
.room{display:block;background:var(--surface);border:1px solid #232b4a;border-radius:var(--radius);padding:20px;margin:12px 0;color:var(--text);text-decoration:none;min-height:44px}
.room:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.room b{font-size:18px}.room span{display:block;color:var(--muted);margin-top:4px}
@media (prefers-reduced-motion:reduce){*{transition:none}}
</style></head><body><main>
<h1>Teamchat</h1><p class="sub">Rooms</p>
@forelse($rooms as $room)
<a class="room" href="{{ route('rooms.show', $room->name) }}"><b>{{ $room->name }}</b><span>{{ $room->topic }}</span></a>
@empty
<p class="sub">No rooms yet.</p>
@endforelse
</main></body></html>
