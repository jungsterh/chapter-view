# Plan: plan-first screens (items 4, 5, 6)

Status: **approved 2026-11-29, built 2026-12-04** (tickets CV-42, CV-43, CV-44). Item numbers match the task list from 2026-11-27.
The decisions are in **Decisions (Q1–Q5)** and **Decisions made while building** at the end.

## Goal

Open the app on the plan you work on, with as little nesting as possible.
Show only the screens that make sense for the type of plan.

## Before and after

| | Before | Now |
|---|---|---|
| First screen | Dashboard with all plans | The plan you name; else a short plan list (item 4) |
| Top navigation | 4 tabs: Dashboard · Plan · Board · Library | Plan menu in the header + tabs inside the plan (item 5) |
| Depth | Dashboard → Plan → Board, with back buttons | 1 level: plan → tab. Ticket editor and micro apps open on top and close back |
| Board | Every plan has one | Only **project** plans (item 5) |
| Micro apps | Separate Library screen for all plans | **Apps** tab inside each plan (item 6) |

## Item 4: open straight to a plan

How the `open` tool picks the first screen:

```mermaid
flowchart TD
    A[Claude calls open] --> B{plan given?}
    B -- yes --> P[Open that plan on its default tab]
    B -- no --> C{How many active plans?}
    C -- 0 --> E[Empty screen: Create a study plan / Create a project]
    C -- 1 --> P
    C -- 2 or more --> L[Plan list: one row per plan, newest first]
    L -- tap a row --> P
    P --> T{plan type}
    T -- study --> S[Default tab: Chapters, scrolled to the current chapter]
    T -- project --> J[Default tab: Board]
```

- More than one tracker per chat stays possible (you said no to item 8). Claude names the plan when it knows which one you mean; otherwise you pick from the list.
- The plan list replaces the dashboard. It shows title, type, progress and "up next". Nothing else.

## Item 5: screens by plan type

| | Study plan | Project plan | Reading list (CV-45, later) |
|---|---|---|---|
| Tabs | Chapters · Apps · Original · Time Log | Board · Milestones · Apps · Original | List · Apps · Original |
| Default tab | Chapters | Board | List |
| Progress means | Sections ticked | Tickets in a "done" column | Items finished |
| Tickets | None. You tick sections. | Yes. Sections can become tickets. | None |
| Time log | Yes, per chapter | No (Q3) | Optional hours per book, typed in (Q7) |
| Chapter name | "Chapter" | "Milestone" (Q2) | "Book", no parts (Q6) |

The header always has the plan menu (switch plan · All Plans · New Plan · Download Backup) and the plan's progress.

What happens to existing data: a study plan that already has tickets keeps them, but they are hidden. Changing the plan type to project shows them again. Nothing is deleted.

## Item 6: micro apps inside each plan

- Each plan has an **Apps** tab that lists only that plan's micro apps, grouped by chapter (or milestone). Each chapter also shows its micro apps as small buttons. Tap one, and it opens on top of the plan; **Close** goes back to the plan's Apps tab.
- **Micro apps with no plan** appear under "All Plans → Apps Without a Plan", so nothing gets lost (Q4). `open` with `view: apps` and a `query` searches the micro apps of all plans.

## Decisions (Q1–Q5), 2026-11-29

- **Q1.** With 2 or more plans and none named: **show the plan list.**
- **Q2.** In project plans, chapters are called **"Milestones"**. Study plans keep "Chapters".
- **Q3.** The time log is in **study plans only**.
- **Q4.** Micro apps with no plan stay under **"All plans → Apps without a plan"**.
- **Q5.** Add **one more plan type: reading list.** Built later in CV-45.

## Decisions made while building (2026-12-04)

- **Scope.** Study and project plans only. The reading list is built later in CV-45 (Q6–Q8 are now answered, see below).
- **Tickets on study plans are refused** with a clear message: `save_plan` with `createTickets` and kind study, and `update_tickets` create on a study plan. Claude's instructions now say that only project plans have tickets.
- **Dashboard extras.** Download Backup moved into the plan menu. The Recent Activity list was removed.
- **Time Log.** Study plans keep the session list as a 4th tab, shown when time was logged.
- **Tab names for `open`:** `chapters`, `milestones`, `board`, `apps`, `original`, `time`. A tab that the plan type does not have gives its nearest match (chapters ⇄ milestones) or the default tab, with a note for Claude (for example "Study plans have no board").
- **Board filter** runs in the view, so typing filters at once. The server applies the same rule for the text it gives Claude.

## Reading list answers (Q6–Q8), 2026-12-04

These decide the design of the reading list type (CV-45).

- **Q6.** One item is called a **"Book"**. Books have **no parts** to tick, for now.
- **Q7.** The app cannot measure reading time by itself, so there is no time log. Each book has an **optional "Hours" field** that the user types in if they want to track time.
- **Q8.** A book has six fields:
  1. **Title**
  2. **Author**
  3. **Status:** to read · reading · done
  4. **Notes.** Put a link here if you need one. There is no separate link field.
  5. **Rating**
  6. **Hours** (optional)

So the reading list column in the table above becomes: chapter name "Book", time log "Hours per book (optional, typed in)".
