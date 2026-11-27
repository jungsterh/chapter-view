# Plan: plan-first screens (items 4, 5, 6)

Status: **proposal, waiting for approval**. Item numbers match the task list from 2026-11-27.
Questions to answer are marked **Q1, Q2, …** at the end.

## Goal

Open the app on the plan you work on, with as little nesting as possible.
Show only the screens that make sense for the type of plan.

## Today and proposed

| | Today | Proposed |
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

```mermaid
flowchart LR
    subgraph Header["Header (always)"]
        H1[Plan menu: switch plan · All plans · New plan]
        H2[Progress]
    end
    subgraph Study["Study plan"]
        S1[Chapters<br/>sections to tick, notes, time]
        S2[Apps<br/>micro apps by chapter]
        S3[Original<br/>the plan text as first saved]
    end
    subgraph Project["Project plan"]
        P1[Board<br/>tickets in columns]
        P2[Milestones<br/>the chapters, with their tickets]
        P3[Apps]
        P4[Original]
    end
    Header --> Study
    Header --> Project
```

| | Study plan | Project plan |
|---|---|---|
| Tabs | Chapters · Apps · Original | Board · Milestones · Apps · Original |
| Default tab | Chapters | Board |
| Progress means | Sections ticked | Tickets in a "done" column |
| Tickets | None. You tick sections. | Yes. Sections can become tickets. |
| Time log | Yes, per chapter | Optional (Q3) |
| Chapter name | "Chapter" | "Milestone" (Q2) |

What happens to existing data: a study plan that already has tickets (for example one made with `createTickets`) keeps them, but they are hidden. Changing the plan type to project shows them again. Nothing is deleted.

## Item 6 explained: micro apps inside each plan

A **micro app** is something interactive that Claude made in a chat and you saved: a quiz, a calculator, a diagram, a cheat sheet.

- **Today:** all saved micro apps from all plans are in one separate **Library** screen. To find the quiz for chapter 3 of your SQL plan, you leave the plan, open the Library, and search or filter.
- **Proposed:** each plan has an **Apps** tab that lists only that plan's micro apps, grouped by chapter. Each chapter in the Chapters tab also shows its micro apps as small buttons. Tap one, and it opens on top of the plan; close it to go back.
- **Micro apps with no plan:** they appear under "All plans → Apps without a plan", so nothing gets lost. (Q4)

## Workflow with Claude

```mermaid
sequenceDiagram
    actor You
    participant C as Claude (chat)
    participant S as chapter-view server
    participant V as View (side panel or full screen)
    You->>C: "Make a 4-week SQL study plan"
    C->>S: save_plan (study, source text)
    S-->>V: open the new plan on Chapters
    You->>V: tick a section, add a note
    V->>S: update (direct, no chat message)
    You->>C: "I finished chapter 2"
    C->>S: update_progress (chapter 2 done)
    V->>S: refresh every 15 s, or Claude calls refresh_view
    S-->>V: chapter 2 shows done
    You->>V: tap "Study with Claude" on chapter 3
    V->>C: message: "Help me study chapter 3 of SQL"
    C->>S: save_micro_app (quiz for chapter 3)
    S-->>V: quiz appears in Apps and under chapter 3
```

## Tools after item 7 (approved)

17 tools for Claude become 8. The view keeps its own helper tools.

| New tool | Replaces |
|---|---|
| `open` | open_dashboard, show_plan, show_board, show_library, open_micro_app |
| `save_plan` | create_plan, update_plan |
| `update_progress` | update_chapter, log_study_session |
| `update_tickets` | create_tickets, update_ticket |
| `save_micro_app` | save_micro_app |
| `export` | export_plan, get_micro_app_source, and a full backup (item 10) |
| `find` | list_plans, search |
| `delete` | delete_item |

Item 7 ships first, with today's screens. Items 4–6 then change only what `open` shows.

## Questions for you

- **Q1.** With 2 or more plans and none named: show the plan list (proposed), or open the plan you used last?
- **Q2.** In project plans, call chapters "Milestones"? Or keep "Chapters" for both types?
- **Q3.** Keep the time log in project plans, or only in study plans?
- **Q4.** Micro apps with no plan: keep them under "All plans" (proposed), or ask Claude to attach every micro app to a plan?
- **Q5.** More plan types later (for example "reading list" or "habit")? If yes, name them, and I will design their tabs the same way.
