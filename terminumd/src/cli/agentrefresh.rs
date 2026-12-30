// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum's agent integration kept current by an install and taken out by an uninstall (AC-16,
//! AC-97), only in an agent where the user ran `terminum hooks install` before: never added elsewhere.
//! A failure is a warning: the install, upgrade or uninstall goes on.

use std::time::Duration;

use super::agentsetup::{self, claude, codex_home, codex_mcp_add, installed, marker, mcp_installed, plugin_dir, program,
                        remove_claude, remove_codex, replace_checked, resolved, write_plugin, MARKET, PLUGIN};
use serde_json::Value;

use super::Ctx;

/// One `claude` call's limit here: a local marketplace answers in a second or two; a claude that
/// hangs costs at most 20 s (its first call unanswered stops the rest), four slow calls 80 s, not 4 minutes.
pub const QUICK: Duration = Duration::from_secs(20);

fn warn(ctx: &Ctx, agent: &str, what: &str, e: &str) {
    ctx.say(format!("Warning: {}: {what} ({e}); run terminum hooks install", agentsetup::label(agent)));
}

/// After an install or upgrade came up: Claude Code's plugin installed again when it was made by
/// another build, lacks its MCP server or its hooks file is not this build's.
/// Codex's MCP block and the synchronous hooks' settings are made current.
pub fn refresh(ctx: &Ctx) {
    if installed(ctx, "claude") {
        let made = std::fs::read_to_string(marker(ctx)).unwrap_or_default();
        let hooks = std::fs::read_to_string(plugin_dir(ctx).join("hooks/hooks.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
        if (made.trim() != crate::config::build_id() || !plugin_dir(ctx).join(".mcp.json").is_file()
            || hooks != Some(agentsetup::claude_hooks(&agentsetup::command(ctx, "claude"))))
            && let Err(e) = update_claude(ctx) {
            warn(ctx, "claude", "terminum's plugin was not refreshed; the one installed stays", &e);
        }
    }
    if installed(ctx, "codex") && let Err(e) = codex_mcp(ctx) {
        warn(ctx, "codex", "terminum's MCP server was not refreshed", &e);
    }
    if installed(ctx, "codex") && let Err(e) = refresh_codex_hooks(ctx) {
        warn(ctx, "codex", "terminum's synchronous hooks were not updated", &e);
    }
}

/// Refresh terminum's synchronous entries only in a file as terminum writes it.
fn refresh_codex_hooks(ctx: &Ctx) -> Result<(), String> {
    let path = resolved(&codex_home(ctx).join("hooks.json"))?;
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let mut v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let pretty = |v: &serde_json::Value| serde_json::to_string_pretty(v).map(|t| t + "\n").map_err(|e| e.to_string());
    let was = pretty(&v)?;
    let changed = codex_sync_hooks(&mut v, &agentsetup::command(ctx, "codex"));
    if changed.is_empty() {
        return Ok(());
    }
    if was != text {
        return Err(format!("{} is laid out by hand, so it was left as it is", ctx.shown(&path)));
    }
    replace_checked(&path, Some(&text), &pretty(&v)?)?;
    changed.into_iter().for_each(|line| ctx.say(line));
    Ok(())
}

/// This build's plugin over the installed one, never taken out first (a failing claude would
/// leave no hooks): the local marketplace updated, the plugin updated, then seen in `plugin list`.
pub(super) fn update_claude(ctx: &Ctx) -> Result<(), String> {
    write_plugin(ctx)?;
    claude(ctx, QUICK, &["plugin", "marketplace", "update", MARKET])?;
    claude(ctx, QUICK, &["plugin", "update", PLUGIN])?;
    let list = claude(ctx, QUICK, &["plugin", "list"])?;
    if !list.contains(PLUGIN) {
        return Err(format!("claude plugin list does not show {PLUGIN}"));
    }
    std::fs::write(marker(ctx), crate::config::build_id()).map_err(|e| e.to_string())?;
    ctx.say("Claude Code: terminum's plugin (hooks and MCP server) is updated; sessions started from now on use it.");
    Ok(())
}

/// Codex's config.toml with this build's MCP block, said only when it changed.
fn codex_mcp(ctx: &Ctx) -> Result<(), String> {
    let conf = resolved(&codex_home(ctx).join("config.toml"))?;
    let toml = std::fs::read_to_string(&conf).ok();
    let new = codex_mcp_add(toml.as_deref(), &program(ctx)).map_err(|e| format!("{}: {e}", conf.display()))?;
    if toml.as_deref() != Some(new.as_str()) {
        replace_checked(&conf, toml.as_deref(), &new)?;
        ctx.say(format!("Codex: terminum's MCP server refreshed in {}.", ctx.shown(&conf)));
    }
    Ok(())
}

/// Before an uninstall removes the command: terminum's hooks and MCP server out of every agent
/// that has them, so none is left calling a missing command.
pub fn remove(ctx: &Ctx) {
    if installed(ctx, "claude") && let Err(e) = remove_claude(ctx, QUICK) {
        ctx.say(format!("Warning: Claude Code: terminum's plugin was not removed ({e}); remove it with claude plugin uninstall terminum@terminum-local"));
    }
    if (installed(ctx, "codex") || mcp_installed(ctx, "codex")) && let Err(e) = remove_codex(ctx) {
        ctx.say(format!("Warning: Codex: terminum's hooks or MCP server were not removed ({e}); take terminum's lines out of hooks.json and config.toml"));
    }
}

/// Only terminum's prompt and session-end commands, and the one before Codex's question, run in the foreground.
pub fn codex_sync_hooks(v: &mut Value, cmd: &str) -> Vec<&'static str> {
    let prompt_cmd = agentsetup::prompt_command(cmd);
    let mut messages = Vec::new();
    if codex_sync_hook(v, "SessionEnd", cmd, None) {
        messages.push(CODEX_RETRUST);
    }
    if codex_sync_hook(v, "UserPromptSubmit", cmd, Some(&prompt_cmd)) {
        messages.push("Codex: trust terminum's changed UserPromptSubmit hook in /hooks once.");
    }
    if codex_ask_hook(v, cmd) {
        messages.push("Codex: trust terminum's new hook before request_user_input_async in /hooks once.");
    }
    messages
}

/// The entry before Codex's question beside terminum's own before every tool, added once and last: Codex keeps its trust in an
/// entry by its place in the list.
fn codex_ask_hook(v: &mut Value, cmd: &str) -> bool {
    let Some(entries) = v.pointer_mut("/hooks/PreToolUse").and_then(Value::as_array_mut) else { return false };
    let ask = agentsetup::ask_command(cmd);
    let there = entries.iter().any(|e| e["hooks"].as_array().is_some_and(|hooks| hooks.iter().any(|h| h["command"] == ask)));
    let add = !there && entries.iter().any(|e| agentsetup::is_ours(e, cmd));
    if add {
        entries.push(agentsetup::ask_entry(cmd));
    }
    add
}

fn codex_sync_hook(v: &mut Value, event: &str, cmd: &str, prompt_cmd: Option<&str>) -> bool {
    let mut changed = false;
    let entries = v.get_mut("hooks").and_then(|h| h.get_mut(event)).and_then(Value::as_array_mut);
    for e in entries.into_iter().flatten() {
        for h in e.get_mut("hooks").and_then(Value::as_array_mut).into_iter().flatten()
            .filter(|h| h["command"] == cmd || (prompt_cmd.is_some() && agentsetup::owns_command(h, cmd))) {
            changed |= h.as_object_mut().and_then(|o| o.remove("async")).is_some();
            if let Some(p) = prompt_cmd && (h["command"] != p || h["timeout"] != agentsetup::FOREGROUND_TIMEOUT) {
                h["command"] = serde_json::json!(p);
                h["timeout"] = serde_json::json!(agentsetup::FOREGROUND_TIMEOUT);
                changed = true;
            }
        }
    }
    changed
}

/// What install and refresh say when terminum's SessionEnd entry changed (its trust hash with it).
pub const CODEX_RETRUST: &str = "Codex: trust terminum's changed SessionEnd hook in /hooks once.";
