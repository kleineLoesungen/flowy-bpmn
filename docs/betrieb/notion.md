# Flows als Doku in Notion

flowy kann eure Flows als Dokumentation nach Notion schreiben und dort aktuell halten (ADR 25). In Notion entsteht eine Datenbank „flowy – Abläufe“ (oder mit dem Namen, den ihr festlegt) mit einer Seite pro Flow: Besitzer, beteiligte Rollen, Tags, Version, Durchlaufzeit, durchschnittliche Laufzeit, Beschreibung, das Diagramm als Bild, darunter die BPMN-Datei der neuesten Version, der Ablauf in Worten und die Datenfelder.

Die BPMN-Datei ist das vollständige Modell im BPMN-Standard: Jedes BPMN-Werkzeug öffnet sie, und Programme lesen daraus Aufgaben, Rollen, Abfolge und Datenfelder. Sie enthält, was jeder in flowy an einem öffentlichen Flow sieht, etwa Adressen von Webhooks, aber nie Werte von Zugangsdaten, und keine Schlüssel geheimer Flows, die er aufruft.

- **Öffentliche Flows** kommen vollständig hinüber.
- **Gesperrte Flows** erscheinen nur mit ihrem Namen.
- **Nur dokumentierte Flows** kommen vollständig hinüber, ohne Link zum Starten; die Spalte „Nur Doku“ ist angehakt.
- **Geheime Flows** verlassen flowy nie. Wird ein Flow geheim oder gelöscht, landet seine Seite im Papierkorb von Notion.

Der Export geht nur in eine Richtung: flowy schreibt, Notion liest. Wer in Notion an diesen Seiten etwas ändert, verliert es beim nächsten Export. Ein Hinweis auf der Datenbank und auf jeder Seite sagt das und verlinkt zurück zu flowy.

## Sichten und Spalten

Die Datenbank öffnet in der Sicht **Flows**: Name, Tags, „In flowy öffnen“ und „Vorgang starten“, also das, was man im Alltag braucht. Sie ist die erste Sicht, deshalb zeigt Notion sie beim Öffnen. Die Sicht **Tabelle** zeigt alle Spalten.

- **Besitzer** ist die Rolle, der der Flow gehört.
- **Rollen** listet alle Rollen, die am Flow beteiligt sind: wer ihn starten darf und wer seine Aufgaben erledigt. Aufgaben für die vorgesetzte Person dessen, der den Vorgang startet, stehen als „Vorgesetzter“ drin. Die Lane „Jeder“ steht als „Jeder“ drin, in englischen Exporten als „Everyone“.

Datenbanken aus einer früheren flowy-Version bekommen beim nächsten Abgleich beide Sichten und die Spalte „Rollen“; die Spalte „Rolle“ heißt danach „Besitzer“. Hatte die Datenbank nur die Sicht, die Notion beim Anlegen macht, wird sie zur Sicht „Flows“; eigene Sichten bleiben, wie sie sind, und „Flows“ kommt davor. Die Sicht „flowy“ einer früheren Version weicht „Flows“.

## Vorgang aus Notion starten

Jede Flow-Seite hat oben den Link **▶ Vorgang starten**, die Datenbank dazu die Spalte „Vorgang starten“. Der Link öffnet in flowy gleich das Start-Formular des Flows; „In flowy öffnen“ zeigt den Flow selbst. Beide Links funktionieren auch, wenn man in flowy noch nicht angemeldet ist: Nach der Anmeldung geht es direkt weiter.

Notion zeigt den Link allen, die die Seite sehen; ob jemand starten darf, prüft flowy:

- Wer die Rolle der Start-Lane hat, landet im Start-Formular.
- Wer sie nicht hat, sieht in flowy einen Hinweis, welche Rolle fehlt. Rollen vergeben Admins unter **Rollen**.
- Einen gesperrten Flow öffnet nur, wer ihn in flowy sehen darf.

Datenbanken aus einer früheren flowy-Version bekommen die Spalte beim nächsten Abgleich von selbst, und jede Seite wird einmal neu geschrieben.

## Wie lange es wirklich dauert

Neben der geplanten Durchlaufzeit steht in der Spalte „Ø Laufzeit (Arbeitstage)“, wie lange die abgeschlossenen Vorgänge eines Flows im Schnitt gedauert haben. Im Ablauf steht bei jeder Aufgabe, wie lange sie im Schnitt bis zum Erledigen offen war, unter einem Arbeitstag in Stunden. Gezählt wird nur Zeit innerhalb der Arbeitszeit (Montag bis Freitag), die Admins unter **Mehr → Arbeitszeit** festlegen. Geplante Bearbeitungszeiten stehen so drin, wie sie im Flow gesetzt sind, etwa „1,5 Arbeitstage“ oder „4 Stunden“.

Eine Seite wird neu geschrieben, sobald sich ein Durchschnitt ändert. Die Anzahl der Vorgänge dahinter steht nur in flowy, damit nicht jeder erledigte Vorgang alle Seiten neu schreibt. Gesperrte Flows zeigen keine Durchschnitte.

Einrichten kann das nur, wer in flowy Admin ist.

## 1. Verbindung in Notion anlegen

Dafür musst du in Notion Workspace Owner sein.

1. Öffne in Notion das Developer-Portal (Einstellungen → Verbindungen → Verbindungen entwickeln, oder direkt `https://app.notion.com/developers/connections`).
2. Lege eine neue **interne Verbindung** an, etwa mit dem Namen „flowy“, im Workspace, in dem die Doku liegen soll.
3. Wähle als Anmeldeart **API-Token**.
4. Unter den Fähigkeiten braucht flowy: Inhalte lesen, Inhalte aktualisieren und Inhalte einfügen. Nutzerinformationen braucht flowy nicht.
5. Kopiere im Reiter **Konfiguration** das API-Token. Es beginnt meist mit `ntn_`.

Notion benennt Menüs gelegentlich um; die aktuelle Beschreibung steht in der [Notion-Dokumentation zu internen Verbindungen](https://developers.notion.com/guides/connections-and-tokens/internal-connections).

## 2. Seite für die Doku freigeben

1. Lege in Notion eine Seite an, unter der die Doku stehen soll, etwa „Abläufe“.
2. Öffne auf dieser Seite oben rechts das Menü **•••**, dann **Verbindungen** und **Verbindung hinzufügen**, und wähle „flowy“.
3. Kopiere den Link der Seite (Menü **•••** → **Link kopieren**).

Die Verbindung sieht nur diese Seite und was darunter liegt, sonst nichts aus eurem Notion.

## 3. Token in flowy hinterlegen

1. Öffne in flowy **Mehr → Zugangsdaten**.
2. Lege neue Zugangsdaten an, etwa mit dem Namen „Notion“, und füge das Token als Wert ein.

flowy zeigt den Wert danach nie wieder an und schreibt ihn in kein Protokoll. Der Export nennt nur die Kennung der Zugangsdaten.

## 4. Export einrichten

1. Öffne in flowy **Mehr → Exporte**.
2. Gib einen Namen ein, etwa „Team-Wiki“, wähle die Zugangsdaten und füge den Link der Notion-Seite ein.
3. Wähle die Sprache der Doku: Deutsch oder English. Vorgewählt ist die Sprache, in der du flowy gerade nutzt.
4. Gib bei Bedarf einen Namen für die Datenbank in Notion ein. Leer heißt sie „flowy – Abläufe“, auf Englisch „flowy – Flows“.
5. Klicke auf **Export einrichten**.

Die Sprache gilt für alles, was flowy selbst schreibt: Spaltennamen, Überschriften, den Hinweis oben auf jeder Seite und die Beschreibung der Schritte. Namen von Flows, Aufgaben, Rollen und Datenfeldern stehen so drin, wie ihr sie vergeben habt. Wer die Doku in einer anderen Sprache möchte, richtet dafür einen zweiten Export ein, gern unter einer anderen Notion-Seite, und entfernt den alten. Exporte, die vor der Sprachwahl eingerichtet wurden, bleiben deutsch.

Der erste Abgleich startet sofort: flowy legt die Datenbank unter der Seite an und schreibt die Flows. Danach gleicht flowy jede Minute ab und schreibt nur, was sich geändert hat.

### Fehlende Diagramme

Versionen, die vor diesem Export oder über die API veröffentlicht wurden, haben noch kein Diagramm. Dann zeigt die Seite **Fehlende Diagramme zeichnen**. Ein Klick zeichnet sie im Browser nach und speichert sie; beim nächsten Abgleich kommen sie nach Notion. Neue Versionen bekommen ihr Diagramm beim Veröffentlichen im Editor von selbst.

## Im Betrieb

Auf **Mehr → Exporte** steht zu jedem Export, wann zuletzt abgeglichen wurde, wie viele Flows drüben sind und ob etwas schiefging.

- **Datenbank umbenennen** gibt der Datenbank in Notion einen neuen Namen; die Seiten bleiben, wo sie sind. Leer bekommt sie wieder den Namen von flowy.
- **Alles neu exportieren** schreibt sofort jede Seite neu, erneuert den Hinweis auf der Datenbank und legt sie neu an, falls jemand sie in Notion gelöscht hat.
- **Pausieren** hält den Export an; nichts wird gelöscht. **Fortsetzen** holt alles Liegengebliebene nach.
- **Entfernen** beendet den Export. Die Seiten in Notion bleiben stehen, werden aber nicht mehr aktualisiert.
- **Fehler zeigen** listet die Flows, deren letzter Export gescheitert ist, mit dem Grund. flowy versucht sie beim nächsten Abgleich wieder.

Häufige Gründe, wenn nichts ankommt:

| Ursache | Was zu tun ist |
|---|---|
| Zugangsdaten nicht lesbar | Unter **Mehr → Zugangsdaten** gibt es die gewählten Zugangsdaten nicht mehr. Neu anlegen oder im Export andere wählen. |
| Notion lehnt das Token ab (401) | Token in Notion neu erzeugen und unter **Zugangsdaten** als neuen Wert speichern. |
| Seite nicht gefunden (404) | Die Seite ist nicht mit der Verbindung geteilt (Schritt 2) oder wurde gelöscht. |
| Notion bremst (429) | Notion erlaubt etwa drei Anfragen pro Sekunde. flowy wartet von selbst; bei vielen Flows dauert der erste Abgleich ein paar Minuten. |

Das Protokoll zeigt jeden Abgleich:

```bash
docker compose logs exporter
```

## Einstellungen

Der Dienst `exporter` läuft mit `docker compose up -d` mit und braucht keine Einstellungen in der `.env`. Ohne eingerichteten Export wartet er nur.

| Einstellung | Bedeutung | Vorgabe |
|---|---|---|
| `EXPORT_INTERVAL_SECONDS` | Abstand zwischen zwei Abgleichen, mindestens 5 | `60` |

Der Exporter erreicht Notion unter `https://api.notion.com` und braucht dafür ausgehendes HTTPS (Port 443).
