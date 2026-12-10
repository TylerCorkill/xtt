---
name: adr
description: Write an Architecture Decision Record (ADR) for xtt in the brain vault's ADR format, and save the same ADR in two places — `docs/arch/` in this repo and `Projects/xtt/decisions/` in the brain vault (~/code/.brain) — then rebuild the vault's project index. Also supersedes or changes the status of an existing ADR in both places. Use whenever an architecture, protocol, storage, rendering, auth or tech-stack decision is made or changed, or the user says "write an ADR", "record this decision", "ADR for X", "supersede ADR 3", or "/adr <topic>".
---

# ADR: write once, save to repo and brain

Every ADR lives in two places with **identical content and filename**:

| Where | Path |
|---|---|
| Repo | `docs/arch/NNNN-short-title.md` (in `/Users/tyler/code/xtt`) |
| Brain | `/Users/tyler/code/.brain/Projects/xtt/decisions/NNNN-short-title.md` |

The brain project is `xtt` (its home note `Projects/xtt/xtt.md` has `repo: "/Users/tyler/code/xtt"`). If that home note is missing, stop and tell the user; new brain projects go through the vault's `new-project` skill, never by hand.

## Format (from the brain's `Templates/ADR.md`)

Re-read `/Users/tyler/code/.brain/Templates/ADR.md` each time and follow it if it has changed. As of writing it is:

```markdown
---
type: adr
project: "[[xtt]]"
summary: <one plain sentence saying what was decided, not "An ADR about X">
status: proposed            # proposed | accepted | rejected | deprecated | superseded
date: YYYY-MM-DD            # the decision's date, filled in (not {{date}})
supersedes:                 # "[[NNNN-old-title]]" or empty
superseded_by:              # "[[NNNN-new-title]]" or empty
---
# <Title in sentence case>

## Context
What is the issue that motivates this decision?

## Decision
What we decided to do.

## Alternatives considered
- <option> — why not

## Consequences
What becomes easier or harder because of this decision.
```

Rules:
- Fill every template placeholder (`{{date}}`, `{{title}}`); never leave the template's prompt text in the body.
- `status`: `accepted` if the user has already made the decision (or it is already in the code), otherwise `proposed`. Ask only if it's genuinely unclear.
- `date`: today for a new decision. For a decision recorded after the fact (from git history), use the date of the commit that introduced it (`git log -1 --format=%as <sha>`).
- Keep the template's four sections and their order. Extra subsections (e.g. `### Wire format`) are fine inside them.
- Link related ADRs as Obsidian wikilinks by filename without `.md` (`[[0003-lww-registers-per-field]]`), and repo docs and code as relative Markdown links from `docs/arch/` (`[ARCHITECTURE.md § Consistency model](../ARCHITECTURE.md#consistency-model)`, `[acl.rs](../../crates/server/src/acl.rs)`). Both render acceptably in GitHub and Obsidian.
- Ground Context/Alternatives in the repo: cite the `docs/` file and section (`ARCHITECTURE.md`, `DESIGN.md`, `AUTH.md`, `notes/bugs.md`), the commit (short sha), or code paths the decision comes from. Don't invent alternatives that weren't considered; if none were recorded, say so.
- One decision per ADR. A commit that bundles several decisions gets several ADRs; a run of commits that refine one decision gets one ADR citing all of them.

## Steps: new ADR

1. **Gather the decision.** From the conversation, `docs/ARCHITECTURE.md`, `CLAUDE.md`, the commit(s) (`git show --stat <sha>`, the message body) and the code. If the decision itself is unclear, ask the user one question; don't guess a decision.
2. **Pick the number.** Next number = 1 + the highest `NNNN` found in *either* `docs/arch/` or the brain's `Projects/xtt/decisions/` (including their `_archive/` folders). Four digits, zero-padded. Slug: lowercase, hyphenated, ≤ 6 words (`0004-one-actor-per-board.md`).
3. **Write the repo copy** at `docs/arch/NNNN-slug.md` (create `docs/arch/` if missing).
4. **Write the brain copy** with the exact same content at `/Users/tyler/code/.brain/Projects/xtt/decisions/NNNN-slug.md`.
5. **Update the repo index** `docs/arch/README.md` — create it if missing with a heading `# Architecture Decision Records`, one line saying ADRs are mirrored in the brain vault and written with the `adr` skill, and a table `| ADR | Status | Date | Decision |`; then add/update one row: `| [NNNN — Title](./NNNN-slug.md) | status | date | summary |`. Keep rows sorted by number. If `docs/ARCHITECTURE.md` doesn't link to `arch/README.md`, add one line near its top pointing there.
6. **Rebuild the brain index** (required by the vault's CLAUDE.md; never edit `_index.md` by hand):

   ```bash
   cd /Users/tyler/code/.brain && python3 .claude/skills/new-project/scripts/build_index.py xtt && python3 .claude/skills/new-project/scripts/build_index.py --check xtt
   ```

   `--check` must exit 0.
7. **Verify the two copies match:** `diff docs/arch/NNNN-slug.md /Users/tyler/code/.brain/Projects/xtt/decisions/NNNN-slug.md` prints nothing.
8. Report both paths. Don't commit unless the user asks (the brain vault is a separate folder; don't commit there either unless asked).

## Steps: supersede / change status

- **Supersede ADR A with new ADR B:** write B as above with `supersedes: "[[A-slug]]"`. In A (both copies) set `status: superseded` and `superseded_by: "[[B-slug]]"`. Don't otherwise rewrite A — ADRs are a history.
- **Accept / reject / deprecate:** change `status` (and `summary` if it no longer reads true) in both copies.
- Then redo steps 5–7 for every ADR touched.
- Archiving: only if the user asks — move the file to `_archive/` next to it in **both** places, then steps 5–7.

## Backfilling from git history

When asked to record decisions already made, list candidates first (number, title, source commits, one-line decision) and let the user pick before writing any. Write accepted ones in commit order so numbers follow history; date each from its earliest commit.

## Drift

If the two copies of an ADR differ (someone edited one side), show the user the `diff` and ask which side wins before writing anything.
