<?php
use Illuminate\Support\Facades\Route;
use App\Http\Controllers\RoomController;

Route::get('/', [RoomController::class, 'index'])->name('rooms.index');
Route::get('/rooms/{room}', [RoomController::class, 'show'])->name('rooms.show');
Route::post('/rooms/{room}/messages', [RoomController::class, 'store'])->name('rooms.messages.store');
Route::get('/health', fn () => response()->json(['ok' => true, 'version' => '0.0.1']));
