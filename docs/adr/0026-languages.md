# 26. Languages

Status: accepted (2026-12-16)

## Context

flowy speaks German only. Teams with people who do not read German, or who prefer English, cannot use it (issue #78). Its texts are of two kinds: the fixed texts flowy itself shows or sends (menus, buttons, hints, error messages, notifications) and what people name and write (flows, tasks, lanes, roles, data fields and their choices, tags, templates, cases). The editor keeps all fixed texts in one module; the services send English error texts with codes, which the editor translates.

## Decision

- **Only fixed texts are translated.** Whatever people name or write stays as they wrote it; translating content would need a translation per catalog entry and BPMN name, and someone to keep them up to date.
- **German and English** to start with. Another language is one more file and one more code; nothing else changes.
- **Each person picks a language** under **Mehr → Darstellung**: Automatic, Deutsch or English. Without a pick, the first of the browser's languages flowy speaks counts (`en-US` is English), else German. The pick is kept in the directory (`PUT /directory/me/language`, `language` in `/directory/me`), not in the browser, so it follows the person to every device and the services can use it: texts made on the server, such as push messages, mails and notes, come in the language of whom they go to. The Notion export (ADR 25) gets a language per export.
- **The editor has a file per language** (`src/messages/de.ts`, `en.ts`). The German file sets the shape; every other language must fill exactly that shape, so a missing or misshaped text fails the type check, and a unit test finds texts left in German. flowy is shown in one language from the start: it picks the language before it fills the page and reloads after a new pick.
- **Dates, times and numbers follow the language**: German as in Germany; English as the browser writes it (US, UK …), else British. Amounts stay in euros. The default name of a case (`<flow> - <creator> DD.MM.YYYY`) is content and keeps its form in every language.
- **The description flowy writes into saved BPMN files** (`FlowyDoc_…`, ADR 21) is a fixed text and comes in the language of whoever saves; it is written anew on every save.
- **The API stays English** with codes for errors; clients translate the codes.
- **Texts made on the server carry every language**, and whoever shows them picks one. The directory knows each person's language: the pick, else the language their browser asked for at their last sign-in (`browser_language`, noted from `Accept-Language`), else German. Services ask it in one call (`POST /internal/users/languages`; `language` also in `/internal/users/{id}`).
  - **Notifications**: apps send title and body as plain text or as `{"de": …, "en": …}` (German required); notify groups the recipients by language and sends each the wording of theirs, push as well as mail, with the mail's subject and footer in that language too.
  - **Notes on automatic tasks**: the engine keeps why a task failed or waited in every language (`errors` in the event, `lastErrors` on the task, beside the German `error` and `lastError` that stay for older clients); the editor shows the wording of the person's language.
  - **The Notion export** is written in the language set for it (`language` in its settings, German if not given): column names, headings, the note on every page and the description of every step. Another language starts over in a new database, like any new settings; exports set up before stay German.

## Consequences

- A text the editor gains needs a German and an English wording in the same change; the type check enforces it.
- A text a service makes needs a German and an English wording in the same change, like the editor's.
- Someone who never picked a language and never signed in with a browser (only API keys) gets German.
- Mixed teams see the same flows with the names people gave them, and everything around them in their own language.
