"""#94 Import and export: an admin downloads a deployed flow and a draft as
.bpmn files, opens a file of another modeler as a new flow, maps its roles,
data field and called flow, sees that the condition goes and what flowy
cannot run, and gets a draft in flowy's standard form; the downloaded file
opens again with nothing to map (ADR 21)."""
import json
import os
import urllib.error
import urllib.request

from playwright.sync_api import expect, sync_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}
BASE = "http://localhost:4173"
STORE = "http://localhost:8080"
DIRECTORY = "http://localhost:8081"
DEV = {"x-user-id": "dev", "x-user-admin": "true", "x-user-roles": "everyone,antragsteller"}


def call(url, method="GET", body=None, content_type="application/json"):
    data = body if isinstance(body, bytes) or body is None else json.dumps(body).encode()
    request = urllib.request.Request(url, data=data, method=method, headers={**DEV, "content-type": content_type})
    try:
        with urllib.request.urlopen(request) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.read()


def deployed_flow():
    call(f"{STORE}/elements", "POST", {"key": "antrag-stellen", "name": "Antrag stellen"})
    status, body = call(f"{STORE}/processes", "POST", {"name": "Urlaubsantrag", "ownerRole": "antragsteller"})
    assert status == 201, (status, body)
    process = json.loads(body)["id"]
    xml = open(f"{HERE}/leave.bpmn", "rb").read()
    assert call(f"{STORE}/processes/{process}/draft", "PUT", xml, "application/xml")[0] == 204
    assert call(f"{STORE}/processes/{process}/versions", "POST")[0] == 201
    return process


def flow_named(name):
    processes = json.loads(call(f"{STORE}/processes")[1])
    return next(process for process in processes if process["name"] == name)


def download(page, path):
    """Downloads the flow as shown and returns the file's text."""
    with page.expect_download() as info:
        page.click("#download-bpmn")
    file = info.value
    assert file.suggested_filename == os.path.basename(path), file.suggested_filename
    file.save_as(path)
    return open(path, encoding="utf-8").read()


def export(page, process):
    page.goto(f"{BASE}/#processes?id={process}")
    expect(page.locator("#process-name")).to_have_text("Urlaubsantrag")
    # Unchanged since version 1, the draft is that version.
    expect(page.locator("#download-bpmn")).to_be_visible()
    unchanged = download(page, "/tmp/urlaubsantrag-v1.bpmn")
    assert "Role_antragsteller" in unchanged, unchanged[:400]
    # A changed draft comes as it is, the version as it was deployed.
    xml = open(f"{HERE}/leave.bpmn", encoding="utf-8").read().replace("Review request", "Antrag prüfen")
    assert call(f"{STORE}/processes/{process}/draft", "PUT", xml.encode(), "application/xml")[0] == 204
    page.reload()
    expect(page.locator("#process-name")).to_have_text("Urlaubsantrag")
    draft = download(page, "/tmp/urlaubsantrag.bpmn")
    assert "Antrag prüfen" in draft and "Role_antragsteller" in draft, draft[:400]
    page.click("#view-latest-option")
    expect(page.locator("#read-only-hint")).to_be_visible()
    version = download(page, "/tmp/urlaubsantrag-v1.bpmn")
    assert "Review request" in version and "Antrag prüfen" not in version, version[:400]


def import_foreign(page):
    page.goto(f"{BASE}/#processes")
    page.set_input_files("#import-file", f"{HERE}/foreign.bpmn")
    form = page.locator("#import-form")
    expect(form).to_be_visible()
    expect(page.locator("#import-title")).to_have_text("„foreign.bpmn“ als neuen Flow öffnen")
    expect(page.locator("#import-name")).to_have_value("Bestellung")
    expect(page.locator("#new-process")).to_be_hidden()
    rows = form.locator(".import-row")
    # Einkauf is new (admins create it), HR is mapped to the existing role by hand.
    einkauf = rows.filter(has_text="Einkauf").locator("select")
    expect(einkauf.locator("option:checked")).to_have_text("Neu anlegen: Einkauf (einkauf)")
    personal = rows.filter(has_text="Personalabteilung").locator("select")
    personal.select_option(label="Antragsteller")
    betrag = rows.filter(has_text="Betrag (Zahl)")
    expect(betrag.locator("select").first.locator("option:checked")).to_have_text("Neu anlegen")
    reise = rows.filter(has_text="reise").locator("select")
    expect(reise.locator("option:checked")).to_have_text("Entfernen")
    notes = form.locator(".import-notes")
    expect(notes).to_contain_text("Bedingungen an Flüssen werden entfernt (ja)")
    expect(notes).to_contain_text("intermediateCatchEvent")
    page.screenshot(path=f"{HERE}/094-import.png", full_page=True)
    form.locator("button[type=submit]").click()
    expect(page.locator("#notice")).to_have_text("„Bestellung“ ist importiert. Prüfe den Entwurf und veröffentliche ihn.")
    expect(page.locator("#process-name")).to_have_text("Bestellung")
    expect(form).to_be_hidden()

    process = flow_named("Bestellung")
    assert process["ownerRole"] == "antragsteller", process
    draft = call(f"{STORE}/processes/{process['id']}/draft")[1].decode()
    assert 'partitionElementRef="Role_einkauf"' in draft and 'partitionElementRef="Role_antragsteller"' in draft, draft
    assert "Resource_hr" not in draft and "conditionExpression" not in draft, draft
    assert 'id="Field_betrag"' in draft and "DataObjectReference" not in draft, draft
    assert "__targetRef_placeholder" not in draft, draft
    assert "calledElement" not in draft and "timerEventDefinition" in draft, draft
    roles = json.loads(call(f"{DIRECTORY}/directory/roles")[1])
    assert any(role["key"] == "einkauf" for role in roles), roles
    fields = json.loads(call(f"{STORE}/data-fields")[1])
    assert any(field["key"] == "betrag" and field["type"] == "number" for field in fields), fields


def import_again(page):
    """flowy's own file names only what this installation knows."""
    page.set_input_files("#import-file", "/tmp/urlaubsantrag.bpmn")
    form = page.locator("#import-form")
    expect(form).to_be_visible()
    expect(page.locator("#import-name")).to_have_value("Urlaubsantrag")
    expect(form.locator(".import-row")).to_have_count(0)
    page.fill("#import-name", "Urlaubsantrag (Kopie)")
    form.locator("button[type=submit]").click()
    expect(page.locator("#process-name")).to_have_text("Urlaubsantrag (Kopie)")
    copy = flow_named("Urlaubsantrag (Kopie)")
    draft = call(f"{STORE}/processes/{copy['id']}/draft")[1].decode()
    assert 'flowy:element="antrag-stellen"' in draft and "Role_antragsteller" in draft, draft
    assert f'id="{copy["key"]}"' in draft, (copy["key"], draft[:600])


def refuse_other_files(page):
    page.set_input_files("#import-file", {"name": "notiz.bpmn", "mimeType": "text/plain", "buffer": b"keine Datei"})
    expect(page.locator("#notice")).to_have_text("Das ist keine BPMN-Datei.")
    expect(page.locator("#import-form")).to_be_hidden()


def main():
    process = deployed_flow()
    errors = []
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(**CHROME)
        page = browser.new_page(viewport={"width": 1440, "height": 900}, accept_downloads=True)
        page.on("pageerror", lambda error: errors.append(str(error)))
        export(page, process)
        import_foreign(page)
        import_again(page)
        refuse_other_files(page)
        browser.close()
    assert not errors, errors
    print("IMPORT EXPORT OK")


main()
