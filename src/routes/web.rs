use laravel::prelude::*;

use crate::http::handlers::{rooms, welcome};

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);
    route.get("/rooms", rooms::index);

    route.fallback(async || laravel::abort(404));
}
