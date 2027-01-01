//! What a client can call, by domain.

use crate::{
    accounts, agent, announcements, artifacts, aside, asks, attachments, awake, brain, browser, builds, contacts,
    council, designs, desktop, devices, diagnostics, drafts, files, gateway, git, goals, group, hooks, incidents,
    journal, keybindings, limits, mcp, messages, mobiles, mochis, moves, outside, panel, panel_apps, plugins, policy,
    presence, processes, projects, providers, pulls, push, resources, router::Routes, screens, search, secrets, server,
    settings, speech, steps, talk, tasks, team, telemetry, terminals, threads, todos, transcripts, turns, update,
    usage, wakes, whips, windows, workflows, worktrees,
};

/// Every method, by domain.
pub fn routes() -> Routes {
    let mut routes = Routes::default();
    accounts::routes(&mut routes);
    agent::routes(&mut routes);
    announcements::routes(&mut routes);
    artifacts::routes(&mut routes);
    aside::routes(&mut routes);
    asks::routes(&mut routes);
    attachments::routes(&mut routes);
    awake::routes(&mut routes);
    brain::routes(&mut routes);
    browser::routes(&mut routes);
    contacts::routes(&mut routes);
    council::routes(&mut routes);
    designs::routes(&mut routes);
    panel_apps::routes(&mut routes);
    desktop::routes(&mut routes);
    devices::routes(&mut routes);
    devices::tailscale::routes(&mut routes);
    devices::firewall::routes(&mut routes);
    presence::routes(&mut routes);
    diagnostics::routes(&mut routes);
    drafts::routes(&mut routes);
    files::routes(&mut routes);
    gateway::routes(&mut routes);
    git::routes(&mut routes);
    goals::routes(&mut routes);
    group::routes(&mut routes);
    builds::routes(&mut routes);
    hooks::routes(&mut routes);
    incidents::routes(&mut routes);
    journal::routes(&mut routes);
    keybindings::routes(&mut routes);
    limits::routes(&mut routes);
    mcp::routes(&mut routes);
    messages::routes(&mut routes);
    mobiles::routes(&mut routes);
    screens::routes(&mut routes);
    mochis::routes(&mut routes);
    moves::routes(&mut routes);
    outside::routes(&mut routes);
    panel::routes(&mut routes);
    plugins::routes(&mut routes);
    policy::routes(&mut routes);
    processes::routes(&mut routes);
    projects::routes(&mut routes);
    providers::routes(&mut routes);
    pulls::routes(&mut routes);
    push::routes(&mut routes);
    resources::routes(&mut routes);
    search::routes(&mut routes);
    secrets::routes(&mut routes);
    server::routes(&mut routes);
    settings::routes(&mut routes);
    speech::routes(&mut routes);
    steps::routes(&mut routes);
    tasks::routes(&mut routes);
    talk::routes(&mut routes);
    team::routes(&mut routes);
    telemetry::routes(&mut routes);
    terminals::routes(&mut routes);
    transcripts::routes(&mut routes);
    threads::routes(&mut routes);
    todos::routes(&mut routes);
    turns::routes(&mut routes);
    update::routes(&mut routes);
    usage::routes(&mut routes);
    wakes::routes(&mut routes);
    whips::routes(&mut routes);
    windows::routes(&mut routes);
    workflows::routes(&mut routes);
    worktrees::routes(&mut routes);
    routes
}
