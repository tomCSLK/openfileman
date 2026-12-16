# Zustände (Triage)

Die Skills sprechen von fünf Zuständen. In diesem Repo sind es fett gesetzte Vermerke an einem Schritt in `PLAN.md`
(siehe `issue-tracker.md`), keine GitHub-Labels.

| Zustand im Skill  | Vermerk in `PLAN.md`   | Bedeutung                                                              |
| ----------------- | ---------------------- | ---------------------------------------------------------------------- |
| `needs-triage`    | **gemeldet**           | noch nicht untersucht                                                  |
| `needs-info`      | **Rückfrage offen**    | wartet auf eine Antwort des Nutzers                                    |
| `ready-for-agent` | **bereit, nach „go“**  | fertig beschrieben; Claude setzt es um, sobald der Nutzer „go“ gibt    |
| `ready-for-human` | **macht der Nutzer**   | geht nur beim Nutzer, z. B. ein Test am echten Gerät                   |
| `wontfix`         | **nicht gewählt**      | wird nicht umgesetzt                                                   |

Nennt ein Skill einen Zustand (z. B. „apply the AFK-ready triage label“), den Vermerk aus dieser Tabelle setzen und den alten ersetzen.
Daneben bleiben die üblichen Vermerke der Umsetzung: „umgesetzt JJJJ-MM-TT“, „Test durch den Nutzer offen“, „angenommen“, „erschienen als vX.Y.Z“.
