# Sicherung und Wiederherstellung

flowy sichert sich jede Nacht selbst (ADR 23). Diese Seite erklärt, was gesichert wird, wie du eine Sicherung von Hand anlegst und wie du sie zurückspielst.

## Was gesichert wird

- **Die Datenbank:** Flows und Versionen, Vorgänge mit Verlauf, Daten und Dokumenten, Rollen, Vorgesetzte, Vertretungen, Kataloge und API-Schlüssel. Das gilt für die mitgelieferte und für eine externe Datenbank.
- **Pocket ID**, wenn du den mitgelieferten Login nutzt: Konten, Passkeys und die eingerichteten Anwendungen.

Nicht gesichert wird die Datei `.env`. Bewahre sie getrennt und sicher auf, zum Beispiel in einem Passwort-Manager: ohne `COOKIE_SECRET`, `POCKET_ID_ENCRYPTION_KEY` und die Zugangsdaten nützt eine Sicherung wenig.

## Automatisch jede Nacht

Der Dienst `backup` startet mit `docker compose up -d` und legt ab 2 Uhr eine Sicherung im Ordner `backups/` neben `compose.yml` an. Jede Sicherung ist ein Ordner mit Datum und Uhrzeit, etwa `backups/2026-12-15_0200`.

Aufbewahrt werden die neueste Sicherung jedes der letzten 7 Tage und jeder der letzten 4 Wochen; ältere löscht der Dienst selbst.

Ob es klappt, zeigt das Protokoll:

```bash
docker compose logs backup
```

Einstellungen in der `.env`, alle mit sinnvollen Vorgaben:

| Einstellung | Bedeutung | Vorgabe |
|---|---|---|
| `BACKUP_DIR` | Ordner für die Sicherungen | `./backups` |
| `BACKUP_HOUR` | Ab dieser Stunde wird gesichert (in `TIME_ZONE`) | `2` |
| `BACKUP_KEEP_DAYS` | So viele Tage bleiben | `7` |
| `BACKUP_KEEP_WEEKS` | So viele Wochen bleiben | `4` |

## Von Hand sichern

Vor einem Update oder einer größeren Änderung:

```bash
ops/backup.sh
```

## Zurückspielen

1. Sicherungen anzeigen:

   ```bash
   ops/restore.sh
   ```

2. Eine davon zurückspielen:

   ```bash
   ops/restore.sh 2026-12-15_0200
   ```

   Das Skript fragt nach, hält flowy an, prüft die Sicherung, spielt Datenbank und Pocket ID zurück und startet flowy wieder. **Alles, was seit dieser Sicherung geändert wurde, ist danach weg.**

Ist eine Sicherung beschädigt, bricht das Skript ab, bevor es etwas ändert.

Stammt die Sicherung erst von vor wenigen Minuten, startet Pocket ID danach eventuell erst nach etwa einer Minute: Bis dahin hält es die Sicherung noch für eine laufende Instanz und startet neu.

## Sicherungen woanders aufbewahren

Sicherungen auf derselben Platte schützen vor Fehlern, nicht vor dem Verlust des Servers. Kopiere den Ordner `backups/` regelmäßig auf einen anderen Rechner oder Speicher, zum Beispiel jede Nacht nach der Sicherung:

```bash
# auf einem anderen Rechner, etwa per cron um 4 Uhr
rsync -a --delete server:/pfad/zu/flowy/backups/ /sicherungen/flowy/
```

Die Sicherungen enthalten alle Daten von flowy, auch personenbezogene. Schütze den Ordner und seine Kopien wie die Datenbank selbst.
