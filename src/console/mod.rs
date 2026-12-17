use laravel::schedule::{self, Schedule};

mod environments;
mod golden_copies;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.command("workflow:recover").every_five_minutes();
    schedule.command("workflow:prune").daily();
    schedule.command("preview:prune").daily_at("03:00");
    schedule
        .call(crate::actions::refreshes::start_due)
        .name("start-due-refreshes")
        .every_minute();
}
