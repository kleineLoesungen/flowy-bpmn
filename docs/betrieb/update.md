# Update

flowy wird in kleinen Schritten weiterentwickelt. Ein Update dauert wenige Minuten plus die Zeit, die Dienste neu zu übersetzen. Beim ersten Mal übersetzt Docker alles; danach hebt es das Übersetzte in einem Build-Cache auf und übersetzt nur, was sich geändert hat.

## Vorher

1. **Lesen, was sich ändert:** [CHANGELOG.md](../../CHANGELOG.md). Steht dort etwas unter „Changed“ oder „Removed“, das deine Einstellungen betrifft, zuerst das anpassen. Neue Einstellungen stehen in `.env.example` und haben Vorgaben; nötig wird eine neue Einstellung nur, wenn der Changelog es sagt.
2. **Sichern:**

   ```bash
   ops/backup.sh
   ```

   Merke dir den Namen der Sicherung, zum Beispiel `2026-12-15_0930`.

## Update einspielen

```bash
git pull
docker compose up -d --build
ops/check.sh
```

Datenbank-Änderungen spielen die Dienste beim Start selbst ein; dafür ist nichts zu tun. Auch eine geänderte Gateway-Konfiguration kommt so an: Caddy wird mit ihr neu gebaut und neu gestartet. Pocket ID, PostgreSQL und die anderen fertigen Images kommen in der Version, die `compose.yml` festlegt.

## Zurück auf die alte Version

Die Datenbank-Änderungen lassen sich nicht einzeln zurücknehmen. Zurück geht es deshalb mit Code **und** Sicherung von vor dem Update:

```bash
git log --oneline -5              # den Stand vor dem Update finden
git checkout <stand-vor-dem-update>
docker compose up -d --build
ops/restore.sh 2026-12-15_0930
```

Was seit der Sicherung in flowy geändert wurde, ist danach weg. Melde den Fehler gern als Issue im Repository; mit `git checkout main` kommst du später wieder auf den neuesten Stand.

## Besonderheiten

- **Speicherplatz:** Der Build-Cache belegt einige GB. Wird der Platz knapp, gibt `docker builder prune` ihn frei; das nächste Update übersetzt dann wieder alles.
- **Pocket ID von Version 2 auf 3:** vorher den Ordner von Pocket ID sichern (das macht `ops/backup.sh`); es gibt keinen Weg zurück ohne Sicherung. Der Dienst `pocket-id-volumes` übergibt die Daten an den Nutzer, unter dem Pocket ID 3 läuft.
