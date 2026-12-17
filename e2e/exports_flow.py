"""#48 Exporter: an admin draws a missing diagram, sets up an export to Notion
under a database name of their own, renames the database, pauses, resumes and
refreshes the export, sees why it stands, and removes it; the stand-in for
Notion shows what arrived, with the views "Flows" and "Tabelle" (ADR 25,
issues #156, #159)."""
import json
import os
import subprocess
import time
import urllib.error
import urllib.request

from playwright.sync_api import expect, sync_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}
BASE = "http://localhost:4173"
STORE = "http://localhost:8080"
NOTION = "http://localhost:8090"
ADMIN = {"x-user-id": "dev", "x-user-admin": "true", "x-user-roles": "everyone,antragsteller"}
PAGE_ID = "1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d"


def call(url, headers=None, method="GET", body=None, content_type="application/json"):
    data = body if isinstance(body, bytes) or body is None else json.dumps(body).encode()
    request = urllib.request.Request(url, data=data, method=method, headers={**(headers or {}), "content-type": content_type})
    try:
        with urllib.request.urlopen(request) as response:
            text = response.read()
            return response.status, text
    except urllib.error.HTTPError as error:
        return error.code, error.read()


def notion():
    return json.loads(call(f"{NOTION}/_state")[1])


def wait_for(what, check, seconds=40):
    """Polls `check` until it returns something truthy; the exporter runs every few seconds."""
    deadline = time.time() + seconds
    while time.time() < deadline:
        found = check()
        if found:
            return found
        time.sleep(0.5)
    raise AssertionError(f"timed out waiting for {what}: {json.dumps(notion())[:2000]}")


def setup():
    """A deployed flow without a diagram (as through the API) and a credential with the token."""
    call(f"{NOTION}/_reset", method="POST")
    call(f"{STORE}/elements", ADMIN, "POST", {"key": "antrag-stellen", "name": "Antrag stellen"})
    status, body = call(f"{STORE}/processes", ADMIN, "POST", {"name": "Urlaubsantrag", "ownerRole": "antragsteller"})
    assert status == 201, (status, body)
    process = json.loads(body)["id"]
    xml = open(f"{HERE}/leave.bpmn", "rb").read()
    status, body = call(f"{STORE}/processes/{process}/draft", ADMIN, "PUT", xml, "application/xml")
    assert status in (200, 204), (status, body)
    status, body = call(f"{STORE}/processes/{process}/versions", ADMIN, "POST")
    assert status == 201, (status, body)
    status, body = call(f"{STORE}/credentials", ADMIN, "POST", {"key": "notion", "name": "Notion", "value": "secret_e2e"})
    assert status == 201, (status, body)
    return process


def page_of(state, name):
    for page in state["pages"].values():
        if page["properties"].get("Name", {}).get("title", [{}])[0].get("text", {}).get("content") == name:
            return page
    return None


def set_up_target(page):
    """Draws the missing diagram, then fills the form, wrong page first."""
    expect(page.locator("#missing-diagrams")).to_be_visible()
    expect(page.locator("#draw-diagrams")).to_have_text("Fehlende Diagramme zeichnen (1)")
    page.click("#draw-diagrams")
    expect(page.locator("#exports-notice")).to_have_text("1 Diagramm gezeichnet.")
    expect(page.locator("#missing-diagrams")).to_be_hidden()

    page.fill("#export-name", "Team-Wiki")
    page.select_option("#export-credential", "notion")
    page.fill("#export-page", "meine Seite")
    page.click("#new-export-form button[type=submit]")
    message = page.locator("#export-page").evaluate("element => element.validationMessage")
    assert "kein Link zu einer Notion-Seite" in message, message
    page.fill("#export-page", f"https://www.notion.so/team/Ablaeufe-{PAGE_ID}?pvs=4")
    # The documentation is written in the language flowy is shown in, unless picked otherwise (issue #78).
    expect(page.locator("#export-language")).to_have_value("de")
    expect(page.locator("#export-language option")).to_have_text(["Deutsch", "English"])
    page.fill("#export-database", "Abläufe im Team")
    page.click("#new-export-form button[type=submit]")
    expect(page.locator("#exports-notice")).to_contain_text("Export „Team-Wiki“ eingerichtet")
    expect(page.locator(".export-item")).to_contain_text("in „Abläufe im Team“")
    expect(page.locator(".export-item")).to_contain_text("Sprache: Deutsch")


def check_notion():
    """The database with the note and a page for the flow, with its text and diagram."""
    def exported():
        page = page_of(notion(), "Urlaubsantrag")
        return page if page and page.get("images", 0) >= 1 and "Antrag stellen" in page.get("markdown", "") else None

    page = wait_for("the flow's page", exported)
    assert "Diese Seite wird von flowy exportiert" in page["markdown"], page["markdown"]
    # Beside the diagram, the BPMN file for tools and programs.
    files = page["files"]
    assert [(file["filename"], file["content_type"]) for file in files] == [("urlaubsantrag.bpmn", "application/xml")], files
    assert "<bpmn:definitions" in files[0]["content"], files[0]["content"][:300]
    # Both links go over the query, so they survive the login (issue #143).
    start = page["properties"]["Vorgang starten"]["url"]
    assert start.startswith("https://flowy.test/?flow=") and start.endswith("&start=1"), start
    assert f"[▶ Vorgang starten]({start})" in page["markdown"], page["markdown"]
    # The owner and every role that takes part (issue #156).
    assert page["properties"]["Besitzer"]["select"]["name"] == "Antragsteller", page["properties"]
    roles = [option["name"] for option in page["properties"]["Rollen"]["multi_select"]]
    assert roles == ["Antragsteller", "Vorgesetzter"], roles
    state = notion()
    database = next(iter(state["databases"].values()))
    assert database["title"] == "Abläufe im Team", database
    assert database["parent"]["page_id"] == "1a2b3c4d-5e6f-7a8b-9c0d-1e2f3a4b5c6d", database
    # The database opens in its first view "Flows" with the columns to work with;
    # "Tabelle" shows them all (issues #156, #159).
    names = [view["name"] for view in state["views"].values()]
    assert names == ["Flows", "Tabelle"], names
    views = {view["name"]: view for view in state["views"].values()}
    shown = [column["property_id"] for column in views["Flows"]["configuration"]["properties"] if column["visible"]]
    assert shown == ["id-Name", "id-Tags", "id-In flowy öffnen", "id-Vorgang starten"], shown
    assert all(column["visible"] for column in views["Tabelle"]["configuration"]["properties"]), views
    note = "".join(part["text"]["content"] for part in database["description"])
    assert "von flowy exportiert" in note and "überschrieben" in note, note
    assert database["description"][1]["text"]["link"]["url"] == "https://flowy.test/", database


def rename_database(page):
    """A new name renames the database; its pages stay (issue #156)."""
    page.once("dialog", lambda dialog: dialog.accept("Prozesse"))
    page.get_by_role("button", name="Datenbank umbenennen").click()
    expect(page.locator("#exports-notice")).to_have_text("Die Datenbank heißt beim nächsten Abgleich „Prozesse“.")
    expect(page.locator(".export-item")).to_contain_text("in „Prozesse“")
    wait_for("the new name", lambda: next(iter(notion()["databases"].values()))["title"] == "Prozesse")
    assert len(notion()["databases"]) == 1, notion()["databases"]


def status_of(page):
    return page.locator(".export-item .export-status")


def pause_resume_refresh(page):
    page.reload()
    expect(status_of(page)).to_contain_text("1 Flow exportiert")
    page.get_by_role("button", name="Pausieren").click()
    expect(status_of(page)).to_contain_text("Pausiert")
    page.get_by_role("button", name="Fortsetzen").click()
    expect(page.locator("#exports-notice")).to_have_text("„Team-Wiki“ exportiert wieder.")
    before = notion()["requests"]
    page.get_by_role("button", name="Alles neu exportieren").click()
    expect(page.locator("#exports-notice")).to_have_text("„Team-Wiki“ wird gerade neu exportiert.")
    wait_for("the refresh", lambda: notion()["requests"] > before)


def secret_and_broken(page, process):
    """A flow that becomes secret leaves Notion; a missing credential stops the export with a reason."""
    assert call(f"{STORE}/processes/{process}", ADMIN, "PATCH", {"visibility": "secret"})[0] == 200
    wait_for("the page in the trash", lambda: page_of(notion(), "Urlaubsantrag")["in_trash"])
    assert call(f"{STORE}/credentials/notion", ADMIN, "DELETE")[0] == 204
    page.reload()
    page.get_by_role("button", name="Alles neu exportieren").click()

    def stuck():
        page.reload()
        expect(page.locator(".export-item")).to_be_visible()
        return page.locator(".export-error").count() > 0

    wait_for("the error", stuck)
    expect(page.locator(".export-error")).to_contain_text("Der letzte Abgleich ist gescheitert:")
    expect(page.locator(".export-error")).to_contain_text("notion")


def main():
    process = setup()
    subprocess.run([f"{HERE}/preview.sh", "dev", "true", "everyone,antragsteller"], check=True)
    with sync_playwright() as p:
        browser = p.chromium.launch(**CHROME)
        page = browser.new_page(viewport={"width": 1280, "height": 900})
        page.goto(f"{BASE}/#more")
        page.locator('.menu-item[data-view="exports"]').click()
        expect(page.locator("#view-exports h2")).to_have_text("Exporte")
        expect(page.locator("#export-list")).to_contain_text("Noch kein Export eingerichtet.")
        set_up_target(page)
        check_notion()
        rename_database(page)
        pause_resume_refresh(page)
        page.screenshot(path=f"{HERE}/140-exports.png", full_page=True)
        secret_and_broken(page, process)

        phone = browser.new_page(viewport={"width": 390, "height": 844})
        phone.goto(f"{BASE}/#exports")
        expect(phone.locator(".export-item")).to_be_visible()
        phone.screenshot(path=f"{HERE}/141-exports-phone.png", full_page=True)
        phone.close()

        page.once("dialog", lambda dialog: dialog.accept())
        page.locator(".export-actions button", has_text="Entfernen").click()
        expect(page.locator("#exports-notice")).to_have_text("Export „Team-Wiki“ ist entfernt.")
        expect(page.locator("#export-list")).to_contain_text("Noch kein Export eingerichtet.")

        # Not for everyone: without the admin flag the menu leaves exports out.
        subprocess.run([f"{HERE}/preview.sh", "bob", "false", "everyone"], check=True)
        bob = browser.new_page()
        bob.goto(f"{BASE}/#more")
        expect(bob.locator('.menu-item[data-view="credentials"]')).to_be_hidden()
        expect(bob.locator('.menu-item[data-view="exports"]')).to_be_hidden()
        browser.close()
    print("EXPORTS OK")


main()
