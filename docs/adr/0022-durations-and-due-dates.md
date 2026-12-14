# 22. Durations of tasks and due dates

Status: accepted (2026-12-14)

## Context

A flow should say how long its steps may take, so that an instance has an expected end and nobody forgets a task (issue #82). People think in working days, not hours: "the approval takes two days". The engine runs only manual steps, automatic tasks, calls and gateways (ADR 3); there are no timers.

## Decision

- **A task done by a person may have a duration in working days**, `flowy:duration="2"`, a whole number from 1 to 260. Automatic tasks have none, because they run at once. **A call task takes as long as the flow it starts**, its throughput time, so it is never set by hand. The model reports `invalid_duration` for anything else and the Store refuses to deploy.
- **Working days are Monday to Friday.** Public holidays count as working days, because they differ by region and keeping a calendar is more than the feature is worth now.
- **BPMN has no place for it.** A timer boundary event would say "something happens after two days", needs an outgoing flow and timer support in the engine (ADR 3). So the duration is an extension and also written in words as `documentation` (ADR 21).
- **The flow's throughput time** is its longest way from the start in working days: after a choice (exclusive gateway) the longer branch counts, parallel branches count by the longest, and a way back is walked once. Tasks without a duration count as none. The Store keeps the throughput of each latest version (`throughput` of a process), computed on deploy with the throughput the called flows have then; the editor computes it live for the draft and shows it beside the owner, with the number of tasks whose days are not known.
- **Due dates:** a task is due on the day that lies its duration in working days after the day it opened; opened on a weekend, counting starts on Monday. A call task is due after what the flow it starts takes; the Store hands these days to the engine with the version (`callDays`), and the engine keeps them with its copy. Days are those of `TIME_ZONE` (default `Europe/Berlin`), which PostgreSQL computes. The end of a running instance is estimated anew whenever it is shown: of every open task, its due day (today if it has none or is overdue) plus the longest way after it; the latest of these.
- **Reminders:** once per task, from `REMINDER_HOUR` (default 7) of its due day, a `reminded` event goes to notify (ADR 13): to the member it is assigned to and their deputies, or else to the role, or to the person and their deputies; tasks of whoever started go to them alone (ADR 12). A task due before and not reminded yet, because the engine was down, is reminded as overdue. Tasks done by people and call tasks not started yet are reminded; automatic tasks never.

## Consequences

- Durations travel with the flow and are readable outside flowy; other tools ignore them.
- Throughput and due dates are upper bounds and estimates, not promises: a choice may take the shorter branch, a person may finish early.
- Holidays shift nothing; if that matters later, a holiday calendar can be added without changing the stored durations.
