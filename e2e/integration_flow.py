"""#38: credentials, webhook/mail/document tasks set up in the modeler, run by the engine."""
import email
import glob
import hashlib
import hmac
import http.server
import json
import os
import subprocess
import threading
import time
import urllib.request

from playwright.sync_api import expect, sync_playwright

# Paths relative to this folder; CHROME picks a browser, otherwise Playwright's own.
HERE = os.path.dirname(os.path.abspath(__file__))
# Playwright's headless shell always denies notifications, so without $CHROME the full Chromium runs.
CHROME = {"executable_path": os.environ["CHROME"]} if os.environ.get("CHROME") else {"channel": "chromium"}

BASE = "http://localhost:4173"
DEV = {"x-user-id": "dev", "x-user-name": "Dev", "x-user-email": "dev@example.org", "x-user-roles": "everyone,antragsteller"}
HOOK_PORT = 9099


def call(method, url, body=None, content_type="application/json", raw=False):
    data = None if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
    request = urllib.request.Request(url, data=data, method=method, headers={**DEV, "content-type": content_type})
    text = urllib.request.urlopen(request).read()
    if raw:
        return text.decode()
    return json.loads(text) if text else None


# A webhook target that answers JSON and remembers what it got.
received = []


class Hook(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", "0"))).decode()
        received.append((self.path, {key.lower(): value for key, value in self.headers.items()}, body))
        answer = json.dumps({"status": "gebucht"}).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(answer)))
        self.end_headers()
        self.wfile.write(answer)

    def log_message(self, *args):
        pass


server = http.server.HTTPServer(("127.0.0.1", HOOK_PORT), Hook)
threading.Thread(target=server.serve_forever, daemon=True).start()

for old in glob.glob("/tmp/mails/*.eml"):
    os.remove(old)
subprocess.run([f"{HERE}/preview.sh", "dev", "true", "everyone,antragsteller"], check=True)
# The directory learns dev's mail address from the gateway headers.
urllib.request.urlopen(urllib.request.Request("http://localhost:8081/internal/enrich", headers=DEV)).read()
call("POST", "http://localhost:8080/data-fields", {"key": "betrag", "label": "Betrag", "type": "text"})
call("POST", "http://localhost:8080/data-fields", {"key": "status", "label": "Status", "type": "text"})
process = call("POST", "http://localhost:8080/processes", {"name": "Reisekosten", "ownerRole": "antragsteller"})
call("PUT", f"http://localhost:8080/processes/{process['id']}/draft", open(f"{HERE}/integration.bpmn").read().encode(), content_type="application/xml")


def select(page, task_id):
    """Selects a task; a click on the selected one would deselect it."""
    shape = page.locator(f'#modeler .djs-element[data-element-id="{task_id}"]')
    if "selected" not in (shape.get_attribute("class") or ""):
        shape.click()


def turn_into(page, task_id, kind):
    select(page, task_id)
    page.locator('.djs-context-pad .entry[data-action="replace"]').click()
    page.locator(f'.djs-popup .entry[data-id="replace-with-{kind}"]').click()
    # The new task stays selected, with its settings open.
    expect(page.locator("#automation-bar")).to_be_visible()


def field(page, label):
    return page.locator("#automation-bar .automation-field", has_text=label).locator("input, select, textarea").first


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(**CHROME, args=["--no-sandbox"])
    errors = []
    page = browser.new_page(viewport={"width": 1760, "height": 1000})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.on("dialog", lambda dialog: dialog.accept())

    # 1. Admins keep credentials; the value is never shown again.
    page.goto(BASE + "/#more")
    page.get_by_role("button", name="Zugangsdaten").click()
    page.fill("#new-credential-name", "HR-System")
    expect(page.locator("#new-credential-key")).to_have_value("hr-system")
    page.fill("#new-credential-value", "s3cr3t-wert")
    page.locator("#new-credential-form").get_by_role("button", name="Anlegen").click()
    expect(page.locator("#credentials-notice")).to_have_text("Zugangsdaten „HR-System“ gespeichert.")
    expect(page.locator("#credential-list .credential-item")).to_have_count(1)
    assert "s3cr3t-wert" not in page.content()
    page.screenshot(path=f"{HERE}/100-credentials.png")

    # 2. Three plain tasks become a document, a webhook and a mail.
    page.goto(BASE + "/#processes")
    page.reload()
    page.locator(".process-item", has_text="Reisekosten").click()
    turn_into(page, "Datei", "document")
    expect(page.locator("#task-bar")).to_be_hidden()
    expect(page.locator("#task-data")).to_be_hidden()
    field(page, "Dateiname").fill("reise-{{ersteller.name}}.json")
    field(page, "Dateiname").press("Tab")
    content = field(page, "Inhalt")
    content.fill('{"betrag": "')
    content.press("End")
    page.locator("#automation-bar summary", has_text="Platzhalter").click()
    page.locator("#automation-bar .placeholder-chip", has_text="{{betrag}}").click()
    content.press("End")
    content.type('", "von": "{{ersteller.name}}"}')
    content.press("Tab")
    page.screenshot(path=f"{HERE}/101-document-task.png")

    turn_into(page, "Melden", "webhook")
    # Answers fill data fields: the webhook keeps the data panel.
    expect(page.locator("#task-data")).to_be_visible()
    field(page, "Adresse").fill(f"http://127.0.0.1:{HOOK_PORT}/hook?vorgang={{{{vorgang.id}}}}")
    field(page, "Adresse").press("Tab")
    field(page, "Inhalt").select_option(label="Dokument „Datei schreiben“")
    # The document is the body: no template, no format.
    expect(page.locator("#automation-bar textarea")).to_have_count(0)
    field(page, "Absicherung").select_option("hmac")
    field(page, "Zugangsdaten").select_option(label="HR-System")
    page.locator("#task-data input").first.fill("Stat")
    page.locator(".picker-option", has_text="Status").first.click()
    page.screenshot(path=f"{HERE}/102-webhook-task.png")

    turn_into(page, "Bestaetigen", "mail")
    field(page, "An").fill("{{ersteller.email}}, chef@example.org")
    field(page, "An").press("Tab")
    field(page, "Betreff").fill("Reisekosten {{betrag}}")
    field(page, "Betreff").press("Tab")
    field(page, "Text").fill("Status: {{status}}\n{{vorgang.link}}")
    field(page, "Text").press("Tab")
    page.locator("#automation-bar .automation-field", has_text="Anhänge").get_by_text("Datei schreiben").click()
    page.screenshot(path=f"{HERE}/103-mail-task.png")

    # An unknown placeholder is a problem the check names.
    select(page, "Bestaetigen")
    field(page, "Betreff").fill("Reisekosten {{gibtsnicht}}")
    field(page, "Betreff").press("Tab")
    page.click("#check")
    expect(page.locator("#problem-list")).to_contain_text("Platzhalter")
    select(page, "Bestaetigen")
    field(page, "Betreff").fill("Reisekosten {{betrag}}")
    field(page, "Betreff").press("Tab")
    page.keyboard.press("Control+s")
    expect(page.locator("#status")).to_contain_text("Gespeichert")
    draft = call("GET", f"http://localhost:8080/processes/{process['id']}/draft", raw=True)
    for part in ['flowy:action="document"', 'flowy:action="webhook"', "<bpmn:sendTask", 'auth="hmac"', 'credential="hr-system"', 'attachments="Datei"', "{{ersteller.email}}"]:
        assert part in draft, (part, draft)
    # What only flowy understands is also said in words, without secrets (issue #100).
    for part in ['id="FlowyDoc_', "ruft den Webhook POST", "HMAC-SHA256", "Zugangsdaten „hr-system“",
                 "schickt eine Mail an {{ersteller.email}}, chef@example.org mit dem Betreff „Reisekosten {{betrag}}“",
                 "erstellt das Dokument", "versucht flowy es zweimal erneut"]:
        assert part in draft, (part, draft)
    assert "s3cr3t-wert" not in draft, draft
    page.click("#deploy")
    expect(page.locator("#notice")).to_have_text("Version 1 ist veröffentlicht.")

    # 3. A run: the person fills in the amount, the rest happens on its own.
    instance = call("POST", "http://localhost:8082/instances", {"processId": process["id"]})
    page.goto(BASE + "/#tasks")
    card = page.locator(".task-card", has_text="Antrag stellen")
    card.get_by_label("Betrag").fill('42 "EUR"')
    card.get_by_role("button", name="Erledigt").click()
    expect(page.locator("#tasks-notice")).to_contain_text("Antrag stellen")
    deadline = time.time() + 20
    while time.time() < deadline and call("GET", f"http://localhost:8082/instances/{instance['id']}")["status"] != "completed":
        time.sleep(0.5)
    page.goto(f"{BASE}/#instance?id={instance['id']}")
    expect(page.locator("#instance-state")).to_contain_text("abgeschlossen")
    documents = page.locator("#instance-documents li")
    expect(documents).to_have_count(1)
    expect(documents).to_contain_text("reise-Dev.json")
    history = page.locator("#instance-history")
    expect(history).to_contain_text("„Datei schreiben“ lief automatisch")
    expect(history).to_contain_text("Antwort 200")
    expect(history).to_contain_text("Mail an 2 Empfänger")
    expect(history).to_contain_text("Status: gebucht")
    expect(page.locator("#instance-data")).to_contain_text("Automatisch")
    page.locator("#instance-history").scroll_into_view_if_needed()
    page.screenshot(path=f"{HERE}/104-instance-automation.png")

    # The download is the document, with JSON escaping.
    href = documents.locator("a").get_attribute("href")
    download = page.request.get(BASE + href)
    assert download.ok, download.status
    assert download.headers["content-disposition"].startswith('attachment; filename="reise-Dev.json"'), download.headers
    assert json.loads(download.text()) == {"betrag": '42 "EUR"', "von": "Dev"}, download.text()

    # The webhook got the document, signed with the credential.
    path, headers, body = received[0]
    assert path == f"/hook?vorgang={instance['id']}", path
    signature = "sha256=" + hmac.new(b"s3cr3t-wert", body.encode(), hashlib.sha256).hexdigest()
    assert headers.get("x-flowy-signature") == signature, headers
    assert json.loads(body)["betrag"] == '42 "EUR"'

    # The mail went out with the attachment.
    deadline = time.time() + 10
    while time.time() < deadline and not glob.glob("/tmp/mails/*.eml"):
        time.sleep(0.5)
    mails = [email.message_from_string(open(name).read()) for name in sorted(glob.glob("/tmp/mails/*.eml"))]
    mail = next(message for message in mails if "Reisekosten" in str(email.header.make_header(email.header.decode_header(message["Subject"]))))
    assert "dev@example.org" in mail["To"] and "chef@example.org" in mail["To"], mail["To"]
    names = [part.get_filename() for part in mail.walk() if part.get_filename()]
    assert names == ["reise-Dev.json"], names
    text = next(part for part in mail.walk() if part.get_content_type() == "text/plain" and not part.get_filename())
    assert f"https://flowy.test/#instance?id={instance['id']}" in text.get_payload(decode=True).decode(), text

    # Phone width: the history stays readable.
    phone = browser.new_page(viewport={"width": 390, "height": 844})
    phone.goto(f"{BASE}/#instance?id={instance['id']}")
    expect(phone.locator("#instance-documents li")).to_have_count(1)
    phone.screenshot(path=f"{HERE}/105-instance-phone.png", full_page=True)

    assert not errors, errors
    print("integration flow OK")
    browser.close()
server.shutdown()
