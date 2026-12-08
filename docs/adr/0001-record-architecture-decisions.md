# ADR 0001: Record architecture decisions

Date: 2026-12-07. Status: accepted.

## Context

The owner does not read code. Agents that work on sat later have no memory
of earlier sessions. Both need the reasons for the structure of the
project.

## Decision

Record each significant decision as an ADR in `docs/adr/NNNN-title.md`,
with the sections Context, Decision and Consequences, and a date and
status line. Do not rewrite an accepted ADR. When a decision changes, write
a new ADR that supersedes the old one, and set the status of the old one to
"superseded by ADR NNNN".

Significant decisions include: languages and frameworks, dependencies with
a large effect, crate structure, data formats, protocols, test strategy,
and every exception to the ground rules.

## Consequences

The ADRs and the devlog are the history of the design. CLAUDE.md tells
agents to read the ADRs that relate to their task.
