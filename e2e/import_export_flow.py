"""#94, #159 Import and export: an admin downloads a deployed flow and a
draft as .bpmn files, opens a file of another modeler as a new flow, maps
its roles, data field and called flow, sees that the condition goes and what
flowy cannot run, and lands on the checked draft; the downloaded file opens
again with nothing to map. Admins download all flows as a ZIP archive and
import many files at once from a ZIP, mapping a credential by its key, while
a floating flow list stays open (ADR 21)."""
import json
import re
import os
import urllib.error
import urllib.request
import zipfile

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
    # The draft is checked at once: the timer is what is left to do.
    expect(page.locator("#notice")).to_have_text(
        "„Bestellung“ ist importiert. Behebe die markierten Probleme und veröffentliche den Flow dann."
    )
    expect(page.locator("#problems")).to_be_visible()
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


def export_all(page):
    """Admins download every flow as .bpmn files in one ZIP archive (issue #159)."""
    with page.expect_download() as info:
        page.click("#export-all")
    file = info.value
    assert re.fullmatch(r"flowy-flows-\d{4}-\d{2}-\d{2}\.zip", file.suggested_filename), file.suggested_filename
    file.save_as("/tmp/flowy-flows.zip")
    expect(page.locator("#notice")).to_have_text("3 Flows heruntergeladen.")
    with zipfile.ZipFile("/tmp/flowy-flows.zip") as archive:
        names = sorted(archive.namelist())
        assert names == ["bestellung.bpmn", "urlaubsantrag-kopie.bpmn", "urlaubsantrag.bpmn"], names
        assert "<bpmn:definitions" in archive.read("bestellung.bpmn").decode()


def import_many(page, process):
    """Admins open a ZIP of several files; a credential named in one goes by its key (issue #159)."""
    leave = open(f"{HERE}/leave.bpmn", encoding="utf-8").read()
    webhook = (
        '<bpmn:serviceTask id="Notify" name="Melden" flowy:action="webhook"><bpmn:extensionElements>'
        '<flowy:webhook url="https://example.com/hook" method="POST" auth="header" header="Authorization" credential="reise-api" />'
        "</bpmn:extensionElements></bpmn:serviceTask>"
    )
    travel = leave.replace('name="Holiday request"', 'name="Reisekosten"').replace(
        '<bpmn:endEvent id="Approved"', webhook + '<bpmn:endEvent id="Approved"'
    )
    with zipfile.ZipFile("/tmp/bulk.zip", "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("flows/reisekosten.bpmn", travel)
        archive.writestr("flows/dienstreise.bpmn", travel.replace('name="Reisekosten"', 'name="Dienstreise"'))
    assert call(f"{STORE}/credentials", "POST", {"key": "reise", "name": "Reise-API", "value": "geheim"})[0] == 201

    # A floating flow list stays open while the import asks.
    page.goto(f"{BASE}/#processes?id={process}")
    expect(page.locator("#process-name")).to_have_text("Urlaubsantrag")
    page.click("#flows-pin")
    page.set_input_files("#import-file", "/tmp/bulk.zip")
    form = page.locator("#import-form")
    expect(form).to_be_visible()
    # Over the diagram a floating list gives way, but not while the import asks.
    page.mouse.move(900, 500)
    expect(page.locator("#flows-sidebar")).to_have_class(re.compile(r"\bheld\b"))
    expect(form).to_be_visible()
    expect(page.locator("#import-title")).to_have_text("2 Dateien als neue Flows öffnen")
    expect(page.locator("#import-name")).to_be_hidden()
    names = form.locator(".import-row input:not([aria-label])")
    expect(names).to_have_count(2)
    expect(names.first).to_have_value("Reisekosten")
    credential = form.locator(".import-row", has_text="reise-api").locator("select")
    expect(credential.locator("option:checked")).to_have_text("Reise-API")
    page.screenshot(path=f"{HERE}/159-import-many.png", full_page=True)
    form.locator("button[type=submit]").click()
    expect(page.locator("#notice")).to_have_text(
        "2 Flows importiert. Du findest sie in der Liste; prüfe und veröffentliche sie dort."
    )
    expect(page.locator("#flows-sidebar")).to_be_visible()
    expect(page.locator(".process-item", has_text="Dienstreise")).to_be_visible()
    travel_flow = flow_named("Reisekosten")
    draft = call(f"{STORE}/processes/{travel_flow['id']}/draft")[1].decode()
    assert 'credential="reise"' in draft, draft
    page.click("#flows-pin")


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
        export_all(page)
        import_many(page, process)
        refuse_other_files(page)
        browser.close()
    assert not errors, errors
    print("IMPORT EXPORT OK")


main()
