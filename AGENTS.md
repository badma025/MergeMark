# MergeMark

## Current work

**Start with [docs/CARD_FORMAT_1_0_PLAN.md](docs/CARD_FORMAT_1_0_PLAN.md)** (decided 23 Dec 2026): the
23 faults a blind audit found in how cards are set all block v1.0.0. The task is
[docs/CARD_FORMAT_FIX_PROMPT.md](docs/CARD_FORMAT_FIX_PROMPT.md); the plan records its status, on the
branch `card-format-1.0`. The two plans below are done apart from their release steps.

[docs/TOPICS_1_0_PLAN.md](docs/TOPICS_1_0_PLAN.md) (decided 18 Oct 2026): topic classification with a
local embedding model, for every subject. It extends the release plan below.

The release plan is [docs/RELEASE_1_0_PLAN.md](docs/RELEASE_1_0_PLAN.md) — MergeMark 1.0,
approved 5 October 2026. Read it before starting work on the import engine, the
desktop app or the release. It records the scope decisions already taken, so do
not re-litigate them; it also corrects two things `ROUND2_HANDOFF.md` and
`TRIAGE_FIX_REPORT.md` now get wrong.

The work is sequenced W0 → W4 step 1 → W1 rounds, with W2, W3 and W5 interleaved.
Run it end to end, reporting at each workstream boundary; the plan's "Where to
stop" section lists the few points that need the user. Do not delegate
implementation to another agent runner (this overrides the Flash section below
for this work).

## Agent skills

### Issue tracker

Issues and specs are tracked in GitHub Issues for `badma025/MergeMark` using the `gh` CLI. See [docs/agents/issue-tracker.md](file:///c:/Users/alimb/Documents/trae_projects/MergeMark/docs/agents/issue-tracker.md).

### Triage labels

Standard 5-role triage label vocabulary (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See [docs/agents/triage-labels.md](file:///c:/Users/alimb/Documents/trae_projects/MergeMark/docs/agents/triage-labels.md).

### Domain docs

Single-context layout (`CONTEXT.md` and `docs/adr/` at the repo root). See [docs/agents/domain.md](file:///c:/Users/alimb/Documents/trae_projects/MergeMark/docs/agents/domain.md).

<!-- BEGIN astra-flash-orchestrator managed policy -->
## Astra-led planning and Flash implementation

For substantial builds, multi-file features, migrations, or refactors, load
`$astra-flash-orchestrator` before implementation. Keep GPT-6 Astra as the root
planner, architect, reviewer, and integrator. Delegate well-specified implementation
bundles to the native `astra_flash_builder` agent through the existing Codex Router.
Use one Flash writer by default; do not create an agent for each tiny coding step.
Prefer this native workflow over an older `flash-build` external-runner skill for
the same task; do not load both execution paths.

Thin-root orchestration is the only supported delegated workflow; there is no
mode selector or alternate full-Astra orchestration setting. After establishing
the contract, give one
Flash worker a coherent end-to-end phase bundle and let it own repository discovery,
implementation, testing, debugging, and routine browser/visual QA inside that
scope. Astra should normally perform one planning batch, one dispatch, one wait,
one batched acceptance review, and one final response. Do not poll for progress,
request status updates, interrupt a healthy run, duplicate the worker's repository
work, or rerun its full validation without a concrete reason.

This is a scoped exception to generic personal defaults such as "one agent" or
"no workers" in this instruction file. Keep those defaults for trivial changes,
unrelated work, and tasks explicitly requested without delegation. It does not
supersede a current user prohibition, repository restrictions, or managed policy.
A Flash child executes its assigned brief; it must not load the orchestration
workflow or delegate further.

Reuse an existing approved spec/plan, including Superpowers or GSD artifacts.
Otherwise establish scope and contracts, plan dependency-ordered phases, then
execute and review each task bundle. Review specification compliance and quality/
security as two lenses in one batched pass. Send all findings in one correction
request and default to at most one correction cycle. Do not repeat approval
questions already resolved by the user's instruction. Material scope changes still
need resolution. Keep final review and sensitive architecture decisions with Astra.

Additional Astra investigation or verification is justified for a concrete
architecture, security, authorization, payments, tenancy, secrets, destructive
migration, production, or shared-infrastructure risk. High assurance is an
exception triggered by evidence, not the routine operating mode.

Do not switch the root to Flash, silently fall back to a different worker model,
launch another agent CLI, loosen permissions, expose secrets, auto-commit,
push, deploy, or start paid setup smoke tests. Normal delegated implementation
uses the provider pinned by the installed V4.1 Flash route; obey the user's
data-sharing and spending restrictions. Installation is not evidence of a
successful routed model request.
<!-- END astra-flash-orchestrator managed policy -->
