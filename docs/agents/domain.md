# Fachbegriffe und Entscheidungen

Wie die Skills die Fach-Doku dieses Repos beim Erkunden lesen.

## Vor dem Erkunden lesen

- **`GLOSSARY.md`** im Wurzelordner.
- **`docs/adr/`**: die Entscheidungen (ADRs), die den Bereich betreffen, in dem gearbeitet wird.

Fehlen diese Dateien, **ohne Meldung weitermachen**: nicht auf ihr Fehlen hinweisen, nicht vorschlagen, sie vorab anzulegen. Der Skill
`/domain-modeling` (über `/grill-with-docs` und `/improve-codebase-architecture`) legt sie erst an, wenn Begriffe oder Entscheidungen
tatsächlich geklärt werden. Neue Dateien auf Deutsch, wie `CLAUDE.md` und `PLAN.md`.

Größere Entscheidungen stehen bisher in `CLAUDE.md` (Abschnitt „Entscheidungen“) und `PLAN.md`; auch diese gelten.

## Aufbau

Ein Fachbereich (die drei Crates `dm-core`, `dm-app`, `dm-i18n` gehören zu einem Programm):

```
/
├── GLOSSARY.md
├── docs/adr/
│   └── 0001-….md
└── crates/
```

## Begriffe aus dem Glossar verwenden

Wo eine Ausgabe einen Fachbegriff nennt (Titel eines Schritts, Umbau-Vorschlag, Vermutung, Name eines Tests), den Begriff aus
`GLOSSARY.md` verwenden, keine Synonyme, die das Glossar ausdrücklich meidet. Fehlt ein Begriff, ist das ein Hinweis: entweder eine
Wortwahl, die das Projekt nicht benutzt (überdenken), oder eine echte Lücke (für `/domain-modeling` vormerken).

## Widersprüche zu Entscheidungen offen ansprechen

Widerspricht eine Ausgabe einer bestehenden Entscheidung, das ausdrücklich sagen, statt sie stillschweigend zu übergehen:

> _Widerspricht ADR-0007 (…), sollte aber neu bedacht werden, weil …_
