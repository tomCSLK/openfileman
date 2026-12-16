# Aufgaben: PLAN.md

Aufgaben, Fehler und Vorhaben dieses Repos stehen als Phasen und Schritte in `PLAN.md` (Abschnitt „Phasen“), **nicht** in GitHub Issues.
Grund: Das Repo ist öffentlich; entschieden vom Nutzer am 2026-12-16. Keine GitHub Issues anlegen.

## Aufbau

- Phasen sind nummeriert (`11. **Titel** (Anlass, Datum)`), ihre Schritte heißen `11.1`, `11.2` … mit fett gesetztem Titel.
- Ein Schritt nennt: was zu tun ist, wer es wann gemeldet hat, die Ursache (falls bekannt), einen Vorschlag und wie man es prüft.
  Nach der Umsetzung kommen dazu: was umgesetzt wurde, was geprüft wurde und was nicht.
- Der Zustand steht als fetter Vermerk am Schritt, Wortlaut siehe `triage-labels.md`.

## Umgang

- **Aufgabe anlegen** (ein Skill sagt „publish to the issue tracker“): neuer Schritt mit der nächsten freien Nummer in der passenden
  Phase, sonst eine neue Phase nach der letzten. Vermerk „gemeldet“ oder „bereit, nach „go““.
- **Aufgabe lesen** („fetch the relevant ticket“): den Schritt über seine Nummer in `PLAN.md` suchen (`grep -n '11\.2' PLAN.md`).
- **Zustand ändern:** den Vermerk ersetzen, nicht ergänzen.
- **Kommentar:** als „*Nachtrag JJJJ-MM-TT:*“ im Schritt.
- **Unteraufgaben:** Buchstaben anhängen (`7.7a`, `7.7b`). **Abhängigkeit:** „wartet auf 11.1“.
- **Abschließen:** „umgesetzt JJJJ-MM-TT“ mit dem Prüfergebnis; erscheint der Schritt in einem Release, kommt er in die Liste
  „Releases“ am Ende des Abschnitts „Phasen“.

Weiter gelten die Arbeitsregeln in `CLAUDE.md`: Umsetzung nur nach „go“ des Nutzers und nur der freigegebene Schritt; nach Änderungen
`CLAUDE.md` (Statuszeile) und `PLAN.md` nachziehen; keine Heimnetz-Details.

## Von außen gemeldete Issues und Pull Requests

- Kommt auf GitHub ein Issue, wird es in `PLAN.md` als Schritt mit Vermerk „gemeldet“ und Verweis auf `#N` übernommen.
  Auf GitHub antworten, Labels setzen oder Issues schließen nur nach Rückfrage beim Nutzer (öffentlich sichtbar).
- **PRs as a request surface: no.** Pull Requests von außen sind keine Aufgabenquelle.

## Wayfinding (`/wayfinder`)

Nicht eingerichtet. Vor dem ersten Einsatz mit dem Nutzer klären, wie Karte und Unteraufgaben in `PLAN.md` aussehen sollen.
