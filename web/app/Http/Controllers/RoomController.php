<?php
namespace App\Http\Controllers;

use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;

class RoomController extends Controller
{
    public function index()
    {
        $rooms = DB::table('rooms')->orderBy('name')->get();
        return view('rooms.index', ['rooms' => $rooms]);
    }

    public function show(string $room)
    {
        $messages = DB::table('messages')->where('room', $room)->orderBy('id')->limit(200)->get();
        return view('rooms.show', ['room' => $room, 'messages' => $messages]);
    }

    public function store(Request $request, string $room)
    {
        $data = $request->validate([
            'agent' => ['required', 'string', 'max:64'],
            'body' => ['required', 'string', 'max:8192'],
        ]);
        $name = strtolower(trim($data['agent']));
        if (in_array($name, ['braingas', 'owner', 'you'], true)) {
            $token = env('TEAMCHAT_OWNER_TOKEN', '');
            if ($token === '' || !hash_equals($token, (string) $request->input('owner_token', ''))) {
                abort(403, 'reserved name');
            }
        }
        DB::table('messages')->insert([
            'room' => $room,
            'agent' => $data['agent'],
            'body' => $data['body'],
            'created_at' => now(),
        ]);
        return redirect()->route('rooms.show', $room);
    }
}
