use laravel::prelude::*;

use crate::http::handlers::{agents, mega, rooms, tasks, welcome};

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);
    route.get("/rooms", rooms::index);
    route.get("/rooms/{room}", rooms::show);
    route.get("/agents", agents::index);
    route.get("/tasks", tasks::index);
    route.get("/mega", mega::page);

    route.fallback(async || laravel::abort(404));
}
