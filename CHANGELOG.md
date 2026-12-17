# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- The Notion export attaches each public flow's BPMN file below its diagram, so tools and programs read the whole model; calls of secret flows stay unnamed there, as everywhere in the export.
- Admins download all flows at once as a ZIP archive and import many `.bpmn` files, or ZIP archives of them, in one go, with one decision for all files per unknown role, data field, element, called flow and credential (issue #159).
- The import maps credentials that webhooks name by key to existing ones, or keeps the key for admins to create; a file never holds their values (issue #159).
- Flows as `.bpmn` files (issue #94, ADR 21): a button beside the draft's actions downloads the flow as shown, the draft or a version. **Datei öffnen** in the flow list makes a new flow from a file of flowy or another modeler: roles and data fields flowy does not know are mapped to existing ones or created (roles only by admins), catalog elements and called flows are mapped or removed, conditions on flows are removed so a person picks the way, and what flowy cannot run is listed. The check on deploy stays as strict as before.
- The Notion export opens in the view "flowy" with name, tags and the links to open and start a flow; the view "Tabelle" shows every column (issue #156). A new column "Rollen" lists every role that takes part, the creator's supervisor as "Vorgesetzter"; the column "Rolle" is now called "Besitzer". Admins may name the database when setting up an export and rename it later with **Datenbank umbenennen**, without starting over. Databases from before get the views and columns at the next round, and every page is written anew once.
- Flows that are only documented (issue #153, ADR 27): "Nur dokumentieren" in a flow's settings keeps it with all others in flowy and in the Notion export, marked "Nur Doku", but nobody starts it and no flow calls it. Its BPMN says so as the standard `isExecutable="false"`. Calls deployed before are listed as conflicts.
- Durations in quarter days or hours (issue #151, ADR 22): a task takes, for example, 1.5 working days or 4 hours, picked with a unit beside the amount. Admins set the working hours under **Mehr → Arbeitszeit** (08:00–16:00 until then); hours count in days with their length, and each version keeps the working day it was deployed with. Due dates round up to whole working days. The Notion export writes durations as they are set.
- Real run times count working hours (issue #152): only time within the working hours on weekdays counts, and averages below a working day read in hours, in flowy and in Notion.
- How long flows and tasks really take (issue #145, ADR 22): beside the throughput time a flow says “im Schnitt 3,5 Arbeitstage (aus 12 Vorgängen)”, counted over its completed cases of all versions; a picked task shows its average under its planned duration, and the data view under each task. The Notion export gets the column “Ø Laufzeit (Arbeitstage)” and the average in every task's step. New API `GET /processes/{id}/run-times`.
- flowy in English (issue #78, ADR 26): every fixed text of the editor comes in German and English, with dates and numbers in the matching format. Each person picks the language under **Mehr → Darstellung**, or leaves it on “Automatic” to follow the browser; German stays the default. The pick is kept in the directory (`PUT /directory/me/language`), so it follows the person to every device. Names of flows, roles, fields and the like are not translated.
- Push messages, mails and the notes on automatic tasks come in each person's language too (issue #78, ADR 26): the one they picked, else the one their browser asked for at their last sign-in. The Notion export gets a language of its own, chosen when it is set up; exports set up before stay German.
- The Notion export links to the start form of every flow (issue #143): a column **Vorgang starten** and the same link at the top of each page, next to **In flowy öffnen**. Both links now survive the login. Databases from before get the column, and every page is written anew once.
- Starting a flow is offered only to members of its start lane's role (issue #143): others see **Vorgang starten** greyed, and a click says which role they lack and that admins hand out roles. The engine still checks the role on every start. Links `/?flow=<id>` and `/?flow=<id>&start=1` open a flow or straight its start form and, unlike links with `#`, survive the login.
- Flows as documentation in Notion under **Mehr → Exporte** (issue #48, ADR 25): admins name a Notion page and credentials with the token; flowy creates a database there with a page per flow (role, tags, version, throughput time, description, diagram, the flow in words, data fields) and keeps it up to date within a minute. Public flows go in full, locked ones by name only, secret ones never; a flow that becomes secret or is deleted goes to Notion's trash. Exports can be refreshed, paused and removed, and show what failed. A note on the database and on every page says that flowy overwrites changes made there and links back. Guide in `docs/betrieb/notion.md`; new setting `EXPORT_INTERVAL_SECONDS`.
- Diagrams of versions deployed through the API or before diagrams were kept can be drawn on the exports page with **Fehlende Diagramme zeichnen**.
- The Store keeps the diagram of every version as SVG, which the editor sends right after deploying, for exports to other systems (issue #48, ADR 25). Only plain drawings are accepted, and they are served so that they cannot run anything.
- Guide and API reference at `/api/docs` (issue #35): how to create keys, call the API and connect AI agents over MCP, in German, and the reference of every service built from its OpenAPI spec for the installed version, without loading anything from outside. The API keys page links to both.
- MCP for AI agents at `/mcp` (issue #35, ADR 24): tools to find and read flows, instances and tasks, start instances, complete tasks, model and deploy flows and fill the catalogs, with the API key's rights and scopes. The API keys page shows the address.
- API keys under **Mehr → API-Schlüssel** (issue #35, ADR 24): everyone creates keys for scripts with the rights they need (Lesen, Arbeiten, Modellieren, and for admins Verwalten) and an expiry of their choice, sees a key only once, renames and revokes it; admins see and revoke everyone's. Every service checks the scopes; a key never manages keys or notification settings.
- Product page in German (`docs/index.html`, GitHub Pages from `docs/`): the everyday problems flowy solves, the main features, two examples with screenshots and how to get started. `e2e/screenshots.sh` takes the screenshots again from a small example (issue #40).
- Guides in German for running flowy (`docs/betrieb`): setup for beginners with the bundled login and database and for advanced setups with an own login provider, database, mail and push, updates and a security checklist. `ops/init-env.sh` writes the beginner's `.env` with random secrets, `ops/check.sh` checks settings, containers, database, services, HTTPS, login provider, mail and backups and says what to fix (issue #37). New settings `COMPOSE_PROFILES` and `OIDC_SCOPE`.
- Nightly backups of the database and Pocket ID's data into `./backups`, kept 7 days and 4 weeks, with `ops/backup.sh` to back up now and `ops/restore.sh` to restore; guide in `docs/betrieb/sicherung.md` (ADR 23, issue #37). New settings `BACKUP_DIR`, `BACKUP_HOUR`, `BACKUP_KEEP_DAYS`, `BACKUP_KEEP_WEEKS`.
- Tasks with a duration are due: task cards and the instance show "fällig am", "heute fällig" or "überfällig seit", a running instance shows when it will likely be done, and on the morning of the due day whoever should do the task, with deputies, gets a reminder (ADR 22, issue #82). New settings `TIME_ZONE` and `REMINDER_HOUR`.
- Tasks get a duration in working days (Monday to Friday); call tasks take as long as the flow they start. The flow shows its throughput time, the longest way through it, beside its owner, the API returns it per process, and the data view shows the days of each task (ADR 22, issue #82).
- Saved flows describe in words what only flowy understands (catalog elements, automatic tasks, what call tasks hand over, field types, choice options, fixed fields), as `documentation` without secrets, so the meaning survives a move to another tool (issue #100).
- Data view of a flow: a switch beside the version shows, in place of the diagram, which task enters or shows which data field, required or fixed, and what call tasks hand over and get back, to read only (issues #99, #120).

### Changed

- The Notion export lists the lane of everyone as "Jeder" ("Everyone") among the roles, and its database opens in the view "Flows", the first one; the view "flowy" of before gives way to it at the next round (issue #159).
- Opening a .bpmn file is a small button beside **Neu**; a floating flow list stays open while the import asks, and one imported flow opens with its draft checked, so it says what is left to do (issue #159).

### Fixed

- The key service's OpenAPI spec named `/` instead of `/api` as its address through the gateway.
- Names with letters beyond ASCII ("Jürgen") from the login provider were dropped, so the directory knew such a person without a name.
- The beginner's guide now says to allow users on the OIDC client in Pocket ID (**Allowed User Groups**); a new client lets nobody in, so sign-in failed (#129).
- Keys suggested from names with accents, for roles and data fields, no longer get hyphens inside words: "Crème brûlée" gives `creme-brulee` (#127).
- Renaming a flow now renames the call tasks that still bear its old name in the drafts of other flows (#119); published versions keep the old name until the next version.
- Renaming a flow now renames its pool in the diagram too (#110); before, only the list and the details showed the new name.
- Call tasks without a name of their own take their flow's name in the diagram and no longer show their id in the task list (#84). Pairs of fields offer only fields of this flow and of the called flow (#84).
- All members of a role that had a task in an instance keep seeing it, also after a colleague completed the task (#79). Before, only those who did it still saw it.
- Flow filters (#74): deleted roles and roles without a flow are no longer offered. Tags offer only what still finds a flow together with the chosen ones, and the list stays open for the next tag. A chosen entry is replaced by typing, without deleting it first, and a tap into the field opens the list again. Removing a tag chip works while the list is open.
- After the first **Veröffentlichen**, **Starten** appears right away, without opening the flow again.
- The documented command for the VAPID key started notify instead of printing a key: the image's entrypoint is already `/service`. It is now `docker compose run --rm --no-deps notify generate-vapid-key`, and notify also accepts the old spelling (#53).

### Added

- Role tasks can be assigned to one member of the role (#80): **Mir zuweisen**, **Zuweisen an …** or **Zuweisung aufheben** on the task card, by members of the role and admins. All members may still complete it. Tasks assigned to me come first and stand out; the tasks page filters by **Mir zugewiesen** and **Nicht zugewiesen**. Whoever gets a task from someone else is notified; the history keeps every assignment.
- The browser flows live in the repository (`e2e/`) and run in CI on every pull request (#89).
- Flows have a short description (#83), kept in the settings and shown in the list and above **Vorgang starten**.
- A changed draft can be discarded (#83): after asking, it goes back to the latest version.
- Instances have a name (#83): chosen at the start or by default „<Flow> - <Ersteller> <Datum>“. The creator, the owner role and admins rename them later; the history keeps the name before. The list, the search and the trash show it.
- The instance view links to its flow (#83), and on wide screens the diagram keeps some room to the edge.

- Flows are public, locked or secret (#73, ADR 20). Of a locked flow everyone sees only the title, and other flows may start it; a secret one is what "gesperrt" was. Existing locked flows become secret. Starting a flow from another one still needs its start role.
- Admins see conflicts under **Mehr → Konflikte**, with their number on **Mehr**: calls to flows that became secret, were archived or are gone. Such calls are refused.
- Call tasks hand data fields over to fields with another key (#72): under **Beim Start übergeben** and **Am Ende übernehmen** a field here is paired with one in the started flow, e.g. „Beginn am“ → „Bereitstellen bis“. Dates move by days, numbers and amounts by a value („− 7 Tage“). **Prüfen** names pairs of different types, offsets that do not fit and fields the other flow does not use.
- CI builds a CycloneDX SBOM of every service and of the editor for each run and release tag (#74).
- Functions over 60 lines fail clippy (`too_many_lines`); long functions were split without changing behaviour (#74).
- A flow starts other flows (#62, ADR 19): in the modeler a task becomes **Vorgang starten** through the wrench menu, with the flow to start and the documents to hand over.
  - Someone of its lane starts it from the task list and becomes the creator of the new instance. The calling flow waits, and several calls can run at once behind a parallel gateway.
  - Data fields with the same key go along, and the fields the task enters come back at the end, together with the new instance's documents.
  - If the new instance is withdrawn or cancelled, the task can be started again. Ending the calling instance ends what it started.
  - Both instances link to each other.
- Reading a flow (#69): whoever may only read a flow (or looks at a published version) taps a task or lane and sees its element, data fields (enter or show, required, fixed) and the settings of automatic tasks.
- After **Starten** the app goes straight to the starter's first task, else to the instance (#69).
- Roles can be deleted by admins (#69), only while no flow uses them; the roles page names the flows that still do. Deleted roles stay a week in **Mehr → Papierkorb**. The directory asks `ROLE_USAGE_URL` (Compose sets it to the Store).
- Admins clear old instances at once (#69) under **Mehr → Papierkorb**: every instance that ended more than 1, 3, 6 months, 1 or 2 years ago goes into the trash, with the number shown first.
- Automatic tasks (#38, ADR 18): in the modeler a task becomes a **Webhook**, **Mail** or **Dokument** through the wrench menu.
  - Templates fill in data fields and values about the instance: `{{ersteller.name}}`, `{{bearbeiter.email}}`, `{{vorgang.link}}`, `{{heute}}` and more. **Prüfen** names unknown placeholders.
  - **Webhook:** any address, also inside the network, with a template or a document as body. It can be secured with an own header or an HMAC signature. A JSON answer fills the task's data fields with the same keys.
  - **Mail:** to fixed addresses or addresses from data fields, with documents as attachments. It needs mail set up in notify (`/internal/mails`).
  - **Dokument:** a file (json, yaml, txt, md, xml, csv) written from the data at that moment. It can be downloaded at the instance.
  - The engine tries again after 1 and 5 minutes. After that the flow goes on, and the history notes what went wrong.
  - Secrets live in **Mehr → Zugangsdaten** (admins). A value is never shown again.
  - The engine needs `PUBLIC_URL` for links (Compose sets it from `DOMAIN`).
- Trash (#66, ADR 17): admins delete elements, data fields and tags (Tags got their own page under **Mehr**); admins and the owner role delete ended instances from their page. Deleted things stay a week in **Mehr → Papierkorb** and can be restored there; then they are removed for good, catalog entries only once no flow uses them any more. Flows that still use a deleted element or data field keep working; **Prüfen** shows a hint to replace it.

- Data fields (#39, ADR 15, ADR 16): a catalog under **Mehr → Datenfelder** (text, multi-line text, number, amount in €, date, choice, yes/no).
  - In the modeler, each task picks the fields it **enters** (optionally required) or **shows**, e.g. so an approval sees what it decides on. New fields can be added right there.
  - A field can be **fixed** for the whole flow: once entered, no later task changes it.
  - Values belong to the instance; later tasks see them filled in and may change those that are not fixed.
  - The instance lists every field of its flow, also the empty ones, with who changed a value last. The history shows every change ("Urlaubstage: 3 → 4").
  - Versions keep the field definitions they were published with.
- Tags for flows (#60): a catalog like the elements; set under **Einstellungen** of a flow by whoever may change it, shown in the flow list. The list filters by tags; several tags must all match.
- Back links return exactly where you came from (#61): from the tasks to an instance and back lands on the tasks again, scrolled as before; the same for the browser's back button and the instance list with its search.

- Notifications (#36, ADR 13): a new core service **notify** sends Web Push to every device a user switched on and, if `SMTP_URL` is set and the user chose it, one mail digest at most every `MAIL_DIGEST_MINUTES` (default 15). The engine reports new tasks (to the role's members, or the assignee and their deputies) and ended instances (to whoever started), never to whoever caused it, through an outbox in the same transaction. Users manage this under **Mehr → Benachrichtigungen**, with a test message. Push needs a VAPID key (`docker compose run --rm --no-deps notify generate-vapid-key`); push endpoints are limited to the browsers' push services. The directory gained `GET /internal/roles/{key}/members`, and `/internal/users/{id}` now includes name and e-mail.
- Everyone picks their main colour (#49) under **Mehr → Darstellung** (lila, blue, petrol, green, orange, pink, graphite); lila stays the default. Kept in the browser.
- Locked flows (#52, ADR 14): a flow can be locked when creating it or later under **Einstellungen**. Then only admins, the owner role, the roles of its lanes and those who take part in its instances see it; everyone else neither finds it in the list nor in the catalog counts. A locked flow cannot have a lane "Jeder" or elements outside lanes: locking is refused with the elements shown, and check and deploy report it. The Store asks the engine who takes part (`ENGINE_URL`).
- The flowy "f" as logo and favicon (SVG), app icons and a web manifest, so flowy can be added to the home screen (needed for push on iPhones).

### Changed

- Faster `docker compose up -d --build`: the Rust services share one build instead of compiling the workspace seven times, and a build cache keeps the compiled crates, so a rebuild compiles only what changed. Changes to docs, e2e flows or Markdown no longer start a rebuild. The cache takes a few GB; `docker builder prune` frees it.
- Caddy's configuration is built into its image (`core/docker/caddy.Dockerfile`) instead of mounted, so `docker compose up -d --build` picks up a changed gateway configuration; recreating Caddy by hand is no longer needed.
- The local test can keep `COMPOSE_FILE` and `COMPOSE_PROFILES` in its `.env`, so `docker compose up -d --build` is the whole command.
- Editor icons come from Lucide (ISC) instead of being drawn by hand; the pin shows whether a click pins or loosens the bar (issue #111).

- The settings of a flow are in the column beside the diagram whenever nothing is selected, instead of unfolding above it (#111). The flow list and the column can be pinned beside the diagram or loosened: loose, they wait at the edge and float over the diagram when the pointer gets there, the column also for a selection, and the diagram keeps the whole width; the browser remembers the choice.
- Old versions of a flow are thinned out (#106): after a week the last version of each day stays, after two weeks the last of each week, after four weeks only one; the newest version always stays. Instances keep running and show their diagram as before.
- The flow view is calmer (#104): the draft actions are icons with tooltips; what a selected lane or task needs sits in a column beside the diagram instead of above it, so the diagram no longer jumps and the lists of pickers, such as the role of a lane, are no longer cut off; data fields and call mappings show as small cards there. Draft and latest version are one click away, older versions wait in a list.
- Locked flows someone may not open are no longer in their flow list or filters (#105). They can still be picked when a call task starts a flow.
- Saved flows carry roles and data fields in their standard BPMN form (#93, #97, ADR 21), so other tools see them: lanes point to a resource per role and their tasks have it as potential owner; data fields are data objects, and tasks enter or show them through data outputs and inputs. Data objects get no shapes, so the diagram stays as it was. Flows saved before keep working and are written the new way the next time they are saved. Opened again, a task lists the fields it shows before those it enters.
- Diagrams from other tools are no longer refused for elements that change nothing in flowy (#92): data objects and data stores, groups, properties, and item definitions, messages and resources. They are kept in the file and ignored. Elements flowy cannot run, like intermediate events or conditions on flows, are still refused.
- Every flow has a key formed from its first name, e.g. `urlaub-beantragen`, that stays when the flow is renamed (#98, ADR 21). It is the id of the BPMN process, and call tasks name the flow they start by it in the standard `calledElement`. Existing flows get their key when the Store starts; their call tasks are written the new way the next time they are saved.
- Diagrams from other tools are no longer refused for elements that change nothing in flowy (#92): data objects and data stores, groups, properties, and item definitions, messages and resources. They are kept in the file and ignored. Elements flowy cannot run, like intermediate events or conditions on flows, are still refused.
- Fixed data fields (#69): once a task fixes a field, later tasks can only show it. Fixing turns later tasks that entered it into showing it, in the same step; "festschreiben" and "Pflicht" only appear where a field can be entered.
- The panels above the diagram take at most 40 % of the height, scroll on their own and can be folded away, so the diagram stays visible (#69).

- **Mehr** is split into **Benutzer** (notifications, appearance, deputies) and **App** (elements, data fields, tags, roles, trash).

- A flow you may edit opens with its latest version, as long as the draft is the same. The first change turns it into the draft; a draft with unpublished changes opens as before.

- The head of an opened flow is tidied up: name with owner and "Gesperrt" on the left, **Vorgänge**, **Starten** and **Einstellungen** on the right. Rename, owner role, visibility and deleting or archiving moved into **Einstellungen**. A second row holds the version and only the actions that fit it: in the draft **Anordnen · Prüfen · Speichern · Veröffentlichen**, for a version the hint that it is read-only. "Deployen" is now called "Veröffentlichen" in the editor.

- Pocket ID 3 (from 2.19, #50). It runs as user 65532: a one-shot service `pocket-id-volumes` hands the existing data to that user, and a new volume holds its cache. Take a backup before updating; going back to 2 needs that backup.
- The lila accent is now #8B4CFF, the colour of the flowy logo; small lila text uses a darker shade for contrast.

- New look (#43): lila accent, a dark rail on the left on larger screens (brand, Aufgaben, Vorgänge, Flows, Mehr, account with initials), the bottom bar on phones, and a dark mode that follows the system. Open tasks carry a lila edge and show who started them; coming tasks are dashed; states are coloured pills; the history is a timeline. Diagrams stay on a light sheet, open at most at 100 % and next to the palette instead of under it. While modelling, a fixed row below the toolbar holds the role or element of the selection, so selecting no longer moves the diagram.
- Tasks in the lane of "Jeder" (or outside lanes) belong to the person who started the instance: everyone may start, but what comes back later is theirs, not every user's; deputies do not take these over. Open tasks of running instances are moved to their creator by a migration. The lane picker says "Jeder (startet; danach der Ersteller)".
- Editor, mobile first: on phones a bar at the bottom (Aufgaben · Vorgänge · Flows · Mehr), on larger screens the same entries in the header. **Aufgaben** is the start page; **Vorgänge** lists the instances one started; **Mehr** leads to Elemente, Vertretung and (admins) Rollen. The view is kept in the URL (`#tasks`, `#processes`, …), so reloading and the back button work.
- Flows on phones: the list fills the screen, an opened flow replaces it ("← Flows"). Diagrams can be viewed and started there; modelling needs a larger screen.
- Built for 200+ users, 50+ roles, 500+ flows and 1000+ elements: every drop-down for roles, people and elements is now a search field with a list of matches (lanes, task elements, owner, role filter, deputy, supervisor). Long lists show the first 50–100 entries and ask to narrow the search.
- Rollen: users are found by name, e-mail or role and edited one at a time (roles as chips, "Rolle hinzufügen", supervisor) instead of a table with one checkbox per role. Roles can be searched.
- New processes preselect the owner role when there is only one sensible choice and ask for it otherwise.
- Process list: the element filter is gone; the text search finds processes by their name and by the names of their elements (also `q` in `GET /api/store/processes`). The role filter stays.
- The navigation is shown to every user (Prozesse, Vertretung); **Rollen** only to admins.
- The editor offers only elements the engine supports: start and end events, tasks (plain, user, manual), exclusive and parallel gateways, text annotations and lanes. Palette, context pad and the replace menu no longer show intermediate events, sub-processes, data objects, pools or other task and gateway types.
- The process list shows only the process names.
- Who is an admin is now decided once, by the directory (`ADMIN_GROUP`), and passed on by the gateway; the Store no longer reads `ADMIN_GROUP`. The Store's `/me` moved to the directory (`/api/directory/me`).

### Fixed

- The web manifest and the app icons no longer go through the login, so the browser can load them without an error in the console.

- Gateway: `/api/store/internal/*` and `/api/engine/internal/*` answer 404, so internal endpoints stay unreachable from outside.
- Editor: after an admin creates roles on the page **Rollen**, the process view knows them without reloading the page.
- Login with Pocket ID: e-mail addresses that the provider has not verified are accepted (`OIDC_ALLOW_UNVERIFIED_EMAIL`, default `true`), so the login needs no mail server. The local setup also shows the reason of a failed login on the error page.
- Login: the browser's favicon request no longer starts a second login that made the callback fail, and the error pages of oauth2-proxy are no longer blocked by the Content Security Policy.

### Added

- Instances can end early (#41): whoever started one may always **withdraw** it, admins and members of the process's owner role may **cancel** it (`POST /api/engine/instances/{id}/cancel`, optional reason). Open tasks disappear for everyone; the history shows who ended it, why and what was open. Instances carry a `status` (`running`, `completed`, `withdrawn`, `cancelled`); the instance view and list show it.
- Editor: **Anordnen** arranges a draft from left to right in one undoable step (#33). Every element stays in its lane and the lanes keep their order; columns follow the flow, parallel and alternative branches spread evenly around their gateways, loops run below, notes move with their element. With several elements selected, the context pad offers bpmn-js' align and distribute.
- Instance view (`#instance?id=…`), reached from task cards, "Demnächst" and the Vorgänge list: the BPMN of the instance's version with every step marked as done (green), in progress (blue) or not started (faded), a legend, the open tasks, and the history with who did what, chosen paths and comments. The engine now logs which gateways, events and sequence flows each step passed; `GET /api/engine/instances/{id}` returns `progress`, and `GET /api/engine/instances/{id}/diagram` the version's BPMN.
- Completing a task takes an optional comment (up to 2000 characters); it is stored with the task and in the instance's history.
- **Demnächst** on the start page: tasks that will or may come to me in running instances, through my roles or as supervisor of the person who started; tasks behind an open decision say which path they depend on (`GET /api/engine/tasks/upcoming`).
- **Vorgänge**: instances of mine, those I am involved in, or all I may see; filtered by status, flow and version, searched by flow or starter, 50 at a time (`GET /api/engine/instances?scope=…&status=…&processId=…&version=…&q=…`). Each flow has a **Vorgänge** button that opens its instances, with counts per version (`GET /api/engine/instances/stats`).
- Directory: `/internal/users/{id}/reports` (whose supervisor a user is), for the look-ahead.
- Engine v1 (ADR 12, #27): starts the latest deployed version of a process, moves the tokens through tasks, exclusive gateways (whoever completes the task before chooses the path) and parallel gateways, and writes an append-only event log per instance. Tasks go to the members of the lane's role, or to the supervisor of the person who started and their deputies; nobody approves their own instance (ADR 10). API: `/api/engine/instances`, `/api/engine/tasks`.
- Editor: **Starten** for deployed processes and the page **Aufgaben** with the open tasks (including choices) and the instances one started.
- Internal endpoints for the engine: the Store's latest deployment (`/internal/processes/{id}/deployment`) and the directory's "stands in for" (`/internal/users/{id}/represented`).
- Element catalog (ADR 11, #18): tasks pick their element from a shared catalog (`flowy:element`); creating a new element right at the task is the exception. The new page **Elemente** lists and searches the catalog; admins rename elements and change descriptions. Checking and deploying reject tasks with elements missing from the catalog.
- Process list filters: search by name and filter by role and element (also `GET /api/store/processes?role=…&element=…&q=…`).
- Lanes for the supervisor of the instance creator (ADR 10): the lane picker offers "Vorgesetzter des Instanzerstellers" next to the roles; the BPMN stores `flowy:performer="creator-supervisor"` instead of a role. Checking and deploying accept such lanes, reject unknown performers and lanes with both a role and a performer, and require a role for the lane of the start event.
- Supervisors and deputies (ADR 10): admins set each person's supervisor on the page **Rollen**; every user names deputies for a period on the new page **Vertretung**. The directory offers them to other services (`/internal/users/{id}`, `/internal/users/{id}/deputies`), so the engine can assign approvals to the supervisor of the instance creator.
- Hand a process over to another role in the editor (toolbar "Rolle"): members of the owner role choose one of their own roles, admins any role.
- Processes belong to a role: members of the role and admins model, deploy and delete them; users need a role to create processes. Deleting a deployed process archives it instead.
- Lanes pick their role from a list in the editor; the role key is stored in the BPMN (`flowy:role`), and checking and deploying reject lanes without or with unknown roles. A new process starts with a lane of its owner role.
- Sign out ("Abmelden") in the editor.
- Roles and users (directory service): users appear after their first sign-in; admins create and rename roles and assign them on the new page **Rollen**. Every signed-in user has the built-in role "Jeder". The gateway passes the caller's roles and admin flag to all services.
- Editor: process list, create processes, model and save drafts (also with Ctrl+S), check them, deploy them as versions and view deployed versions read-only. Problems are listed in German, marked in the diagram and selectable. Unsaved changes are protected by a warning.
- Store API: create processes, save BPMN drafts, check them (`/validate`) and deploy them as immutable, numbered versions. Only admins (`ADMIN_GROUP`) may model and deploy; every signed-in user can read processes and versions.
- BPMN validation of the supported subset with a list of all problems, each with element id and code. Plain and manual tasks count as user tasks, so tasks from the editor's palette work as they are.
- Project skeleton: Caddy gateway with oauth2-proxy login and API key check, optional Pocket ID and PostgreSQL, editor with an empty BPMN diagram, Store, Engine and MCP services with `/health`.
