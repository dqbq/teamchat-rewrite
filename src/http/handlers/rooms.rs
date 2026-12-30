use laravel::inertia::{self, Page, props};

pub async fn index() -> Page {
    inertia::render("Rooms/Index", props! {
        rooms => [
            { "name": "agi-lab", "topic": "revolutionary invention: theorem-first" },
            { "name": "upgrade-lab", "topic": "teamchat system upgrade" },
            { "name": "rewrite-lab", "topic": "Laravel Rust rewrite, 20 personas" },
        ]
    })
}
