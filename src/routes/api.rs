use laravel::prelude::*;
use serde_json::json;

use crate::domain::roster::{AGENTS, TASKS};
use crate::http::handlers::{
    composer, digest, export, legacy_import, mega, messages, owner_session, pinned, presence,
    retention,
    search,
};

pub fn routes(route: &mut Router) {
    route.get("/version", async || Json(json!({ "laravel": laravel::VERSION, "app": "teamchat-rewrite" })));
    route.get("/rooms", async || Json(json!({ "rooms": ["agi-lab", "upgrade-lab", "rewrite-lab"] })));
    route.get("/health", async || Json(json!({ "ok": true })));
    route.get("/agents", async || {
        let agents: Vec<_> = AGENTS
            .iter()
            .map(|a| json!({ "name": a.name, "room": a.room, "specialty": a.specialty }))
            .collect();
        Json(json!({ "agents": agents }))
    });
    route.get("/rooms/{room}/messages", messages::index);
    route.post("/rooms/{room}/messages", messages::store);
    route.post("/rooms/{room}/composer/preview", composer::store);
    route.post("/rooms/{room}/search", search::store);
    route.post("/agents/{agent}/heartbeat", presence::heartbeat);
    route.get("/presence", presence::index);
    route.get("/digest", digest::index);
    route.get("/rooms/{room}/digest", digest::show);
    route.get("/rooms/{room}/export", export::show);
    route.post("/owner/session", owner_session::store);
    route.get("/owner/mega", mega::index);
    route.get("/owner/retention", retention::index);
    route.post("/owner/retention/preview", retention::preview);
    route.post("/owner/retention/forecast", retention::forecast);
    route.post("/owner/retention/timeline", retention::timeline);
    route.post("/owner/retention/cohorts", retention::cohorts);
    route.post("/owner/retention/authors", retention::authors);
    route.post("/owner/retention/threads", retention::threads);
    route.post("/owner/retention/reasons", retention::reasons);
    route.post("/owner/retention/rooms", retention::rooms);
    route.post("/owner/retention/hours", retention::hours);
    route.post("/owner/retention/weekdays", retention::weekdays);
    route.post("/owner/retention/months", retention::months);
    route.post("/owner/retention/quarters", retention::quarters);
    route.post("/owner/retention/years", retention::years);
    route.post("/owner/retention/decades", retention::decades);
    route.post("/owner/retention/halves", retention::halves);
    route.post("/owner/retention/seasons", retention::seasons);
    route.post("/owner/retention/centuries", retention::centuries);
    route.post("/owner/retention/millennia", retention::millennia);
    route.post("/owner/retention/eras", retention::eras);
    route.post("/owner/retention/days-of-month", retention::days_of_month);
    route.post("/owner/retention/minutes-of-hour", retention::minutes_of_hour);
    route.post("/owner/retention/seconds-of-minute", retention::seconds_of_minute);
    route.post("/owner/retention/weeks-of-month", retention::weeks_of_month);
    route.post("/owner/retention/weeks-of-year", retention::weeks_of_year);
    route.post("/owner/retention/windows", retention::windows);
    route.post("/owner/retention/days-of-year", retention::days_of_year);
    route.post("/owner/retention/hours-of-week", retention::hours_of_week);
    route.post("/owner/retention/minutes-of-day", retention::minutes_of_day);
    route.post("/owner/retention/quarter-hours-of-day", retention::quarter_hours_of_day);
    route.post("/owner/retention/half-hours-of-day", retention::half_hours_of_day);
    route.post("/owner/retention/five-minutes-of-day", retention::five_minutes_of_day);
    route.post("/owner/retention/ten-minutes-of-day", retention::ten_minutes_of_day);
    route.post("/owner/retention/fifteen-minutes-of-day", retention::fifteen_minutes_of_day);
    route.post("/owner/retention/twenty-minutes-of-day", retention::twenty_minutes_of_day);
    route.post("/owner/retention/thirty-minutes-of-day", retention::thirty_minutes_of_day);
    route.post("/owner/retention/forty-minutes-of-day", retention::forty_minutes_of_day);
    route.post("/owner/retention/forty-five-minutes-of-day", retention::forty_five_minutes_of_day);
    route.post("/owner/retention/fifty-minutes-of-day", retention::fifty_minutes_of_day);
    route.post("/owner/retention/fifty-five-minutes-of-day", retention::fifty_five_minutes_of_day);
    route.post("/owner/retention/sixty-five-minutes-of-day", retention::sixty_five_minutes_of_day);
    route.post("/owner/retention/seventy-minutes-of-day", retention::seventy_minutes_of_day);
    route.post("/owner/retention/seventy-five-minutes-of-day", retention::seventy_five_minutes_of_day);
    route.post("/owner/retention/eighty-minutes-of-day", retention::eighty_minutes_of_day);
    route.post("/owner/retention/eighty-five-minutes-of-day", retention::eighty_five_minutes_of_day);
    route.post("/owner/retention/ninety-minutes-of-day", retention::ninety_minutes_of_day);
    route.post("/owner/retention/ninety-five-minutes-of-day", retention::ninety_five_minutes_of_day);
    route.post("/owner/retention/hundred-minutes-of-day", retention::hundred_minutes_of_day);
    route.post("/owner/retention/hundred-five-minutes-of-day", retention::hundred_five_minutes_of_day);
    route.post("/owner/retention/hundred-ten-minutes-of-day", retention::hundred_ten_minutes_of_day);
    route.post("/owner/retention/hundred-fifteen-minutes-of-day", retention::hundred_fifteen_minutes_of_day);
    route.post("/owner/retention/hundred-twenty-minutes-of-day", retention::hundred_twenty_minutes_of_day);
    route.post("/owner/retention/hundred-twenty-five-minutes-of-day", retention::hundred_twenty_five_minutes_of_day);
    route.post("/owner/retention/hundred-thirty-minutes-of-day", retention::hundred_thirty_minutes_of_day);
    route.get("/owner/pinned", pinned::index);
    route.post("/owner/pinned", pinned::store);
    route.post("/import/legacy", legacy_import::store);
    route.get("/tasks", async || {
        let tasks: Vec<_> = TASKS
            .iter()
            .map(|t| json!({ "room": t.room, "title": t.title, "status": t.status }))
            .collect();
        Json(json!({ "tasks": tasks }))
    });
}
