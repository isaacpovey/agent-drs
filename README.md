# Agent DRS

A decision review system for AI coding agents. It reads what your [T3 Code](https://github.com/pingdotgg/t3code) agents did, finds the significant decisions they made without asking you, and lets you uphold or overturn each one.

The agent doing the work never decides what you see. A separate model reads the finished work, with the ticket and your messages beside it, and lists what neither of them settled: a new cron job, a changed default, a check that was skipped, a cause stated as fact.

A native macOS app, built with [gpui](https://gpui.rs).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/reviews-dark.png">
  <img alt="A thread about refunds with six decisions, such as an hourly job added as a safety net" src="docs/reviews-light.png">
</picture>

## Reviewing

Threads show up under **Reviews** once their agents have been quiet for ten minutes. Each decision is one line. Select it for what it was chosen instead of and what it means. A red dot marks the ones to stop now.

| | |
|---|---|
| **Uphold** ⌘↵ | You are fine with it. **Uphold all** ⇧⌘↵ does the rest of the thread. |
| **Overturn** ⌘⌫ | Sends the agent a message in its thread: undo this, or do what you wrote instead. |
| **Umpire's call** ⌘U | It was not worth showing you. Nothing is sent. |
| **Open thread** ⌘O | Shows the thread in T3 Code. |

↑ and ↓ move between decisions. **Show smaller decisions** at the end of a thread lists the ones that scored too low. **Everything** also has what you chose yourself and what was undone later.

An overturn goes to the thread you started, also when one of its helpers made the decision.

## How it works

1. The app watches T3 Code's database and only ever reads it.
2. When a thread and its helpers go quiet, a small model reads each turn and writes down every decision in it.
3. A larger model gets those, the ticket, the conversation and what it listed before. It merges them, drops the routine ones, and scores the rest from 0 to 100. From 70 they are listed.

| | Reads | Judges |
|---|---|---|
| Codex | `gpt-6-luna`, low effort | `gpt-6.2-sol`, medium effort |
| Claude Code | Haiku 5.5 | Opus 5.6 |

It uses the `codex` and `claude` commands with the subscriptions you are signed in to. Everything goes through Codex, except threads that its safety filter refuses. Those go to Claude. If both refuse, the thread is listed as not reviewed.

Reviews wait when Codex has used 90% of its week, or Claude 70% of its five hours or 85% of its week, so that your agents can go on. You can lower the limit for Codex in Settings.

It misses some. Look through a thread yourself when a mistake in it would be expensive.

## What leaves your Mac

Your agents' reasoning, commands, edits and messages, and the tickets they read, go to OpenAI or Anthropic. Things that look like keys, tokens and passwords are taken out first, as far as patterns can find them. Reviews are kept in `~/Library/Application Support/Agent DRS/reviews.sqlite`.

## Install

You need macOS 13, T3 Code, the [Codex](https://github.com/openai/codex) command signed in, Xcode for its Metal compiler, and Rust from [rustup](https://rustup.rs). The [Claude Code](https://claude.com/claude-code) command is only used for what Codex refuses.

```sh
./build-app.sh
open "target/release/Agent DRS.app"
```

The first time, it reviews the last 24 hours.

## Trying a change on past work

```sh
cargo run --release -- replay 2026-03-02T00:00:00Z 2026-03-03T00:00:00Z day.sqlite
cargo run --release -- show day.sqlite
```

`replay` reviews what happened in that time as if the app had been running, and saves it apart from your own reviews. It uses the same subscriptions and stops at the same limits. What Codex refused before goes to Claude here too. `show` opens the result without reviewing anything new.

## Licence

[GPL-3.0-or-later](LICENSE). The look and the components come from [DataWicket](https://github.com/isaacpovey/datawicket). See [NOTICE](NOTICE).
