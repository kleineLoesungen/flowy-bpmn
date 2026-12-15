# flowy betreiben

Diese Anleitungen führen Schritt für Schritt durch Einrichtung und Betrieb von flowy auf einem eigenen Server.

## Welcher Weg passt?

| | [Einsteiger](einsteiger.md) | [Fortgeschritten](fortgeschritten.md) |
|---|---|---|
| Für | ein Team, das flowy einfach nutzen will | Organisationen mit eigener IT |
| Login | mitgeliefertes Pocket ID (Passkeys) | eigener Anbieter: Keycloak, Entra ID, Authentik … oder Pocket ID |
| Datenbank | mitgeliefertes PostgreSQL | eigenes PostgreSQL oder mitgeliefertes |
| Mail, Push | aus, später zuschaltbar | nach Bedarf |
| Aufwand | etwa eine Stunde | je nach Anbieter |

Ganz ohne Server, Domain und Login geht es nicht: flowy ist für mehrere Personen gedacht, und jede meldet sich an.

## Im Betrieb

- [Selbstcheck](#selbstcheck): prüft, ob alles läuft, und sagt, was fehlt.
- [Sicherung und Wiederherstellung](sicherung.md): läuft jede Nacht von selbst.
- [Update](update.md): neue Versionen einspielen und notfalls zurück.
- [Sicherheits-Checkliste](sicherheit.md): was du einmal und was du regelmäßig prüfen solltest.
- [Flows als Doku in Notion](notion.md): eure Flows automatisch in Notion nachlesen.

## Selbstcheck

Im Ordner von flowy auf dem Server:

```bash
ops/check.sh
```

Er prüft die Einstellungen in der `.env`, ob alle Container laufen, die Datenbank, die Dienste hinter dem Gateway, Domain und HTTPS, den Login-Anbieter, den Mailserver und die letzte Sicherung. Zu jedem Fehler steht dabei, was zu tun ist; ✗ muss behoben werden, ! ist ein Hinweis.

Am besten nach der Einrichtung, nach jeder Änderung an der `.env` und nach jedem Update.
