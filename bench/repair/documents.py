"""Documents of the kind that language models write: tool calls, extracted data, texts with quotes
and code in them.

TUNING is what the repair was improved with. HELD_OUT was written at the same time, but only its
totals were looked at, so its numbers say how well the repair does with documents that it has not
been made for. There is one exception: one of the broken texts made from it had the repair go on
forever, so that one was looked at, and the rule for a text without its first quote came from it.

The documents are others, but the kinds of damage are the same for both, and all of it was made up
by a program (damage.py). How often a real model makes each of these mistakes is not in here.
"""

TUNING = [
    {
        "name": "search_flights",
        "arguments": {
            "from": "WRO",
            "to": "LIS",
            "date": "2026-03-14",
            "passengers": 2,
            "flexible": True,
            "max_price": 450.5,
        },
    },
    {
        "title": "The Last Lighthouse",
        "author": {"name": "Maren Holt", "born": 1971, "nationality": "Norwegian"},
        "summary": 'A keeper refuses to leave. "The light stays on," she says, and nobody argues.',
        "genres": ["literary fiction", "mystery"],
        "rating": 4.3,
        "in_print": True,
        "awards": None,
    },
    {
        "reasoning": 'The user asked for "something light", so a salad fits better than a stew.',
        "answer": "Greek salad",
        "confidence": 0.82,
        "alternatives": [
            {"name": "Tabbouleh", "why": "It's fresh, quick and vegan."},
            {"name": "Gazpacho", "why": "Cold soup; needs no cooking."},
        ],
    },
    {
        "path": "src/server.py",
        "content": (
            "import json\n\n\ndef handle(request):\n    data = json.loads(request.body)\n"
            '    if "name" not in data:\n        return {"error": "missing name"}, 400\n'
            '    print("got", data["name"])\n    return {"ok": True}, 200\n'
        ),
        "mode": "overwrite",
    },
    {
        "invoice": {
            "number": "FV/2026/03/118",
            "issued": "2026-03-02",
            "seller": {"name": "Baltic Tools sp. z o.o.", "city": "Gdańsk"},
            "lines": [
                {"item": "Cordless drill, 18 V", "count": 2, "price": 389.0, "vat": 23},
                {"item": 'Pipe, 3/4" steel', "count": 10, "price": 24.9, "vat": 23},
                {"item": "Safety glasses", "count": 5, "price": 15.0, "vat": 8},
            ],
            "total": 1102.0,
            "paid": False,
        }
    },
    {
        "questions": [
            {
                "question": "What does \"HTTP\" stand for?",
                "options": [
                    "HyperText Transfer Protocol",
                    "High Tech Transfer Process",
                    "Hyper Tool, Text and Print",
                ],
                "correct": 0,
            },
            {
                "question": 'Which one is a verb: "run", "blue" or "table"?',
                "options": ["run", "blue", "table"],
                "correct": 0,
            },
        ],
        "level": "easy",
    },
    {
        "problem": "Solve $\\frac{x}{2} + \\beta = 5$ for $x$.",
        "steps": [
            "Subtract $\\beta$ from both sides: $\\frac{x}{2} = 5 - \\beta$.",
            "Multiply by 2: $x = 2 \\times (5 - \\beta)$.",
        ],
        "answer": "$x = 10 - 2\\beta$",
    },
    {
        "files": [
            {"path": "C:\\Users\\ann\\notes\\todo.txt", "size": 1204},
            {"path": "C:\\Program Files\\App\\bin\\run.exe", "size": 88212},
        ],
        "pattern": "^\\d{4}-\\d{2}-\\d{2}\\s+\\w+$",
        "matches": 2,
    },
    {
        "tool_calls": [
            {
                "id": "call_1",
                "type": "function",
                "function": {
                    "name": "create_event",
                    "arguments": '{"title": "Team lunch", "at": "2026-05-04T12:30", "guests": ["Ola", "Ben"]}',
                },
            }
        ],
        "content": None,
    },
    {
        "people": [
            {"name": "Zofia Nowak", "age": 34, "email": "zofia@example.com", "tags": ["admin", "billing"]},
            {"name": "Liam O'Brien", "age": 28, "email": "liam@example.com", "tags": []},
            {"name": "Chen Wei (陈伟)", "age": 41, "email": "chen@example.com", "tags": ["support"]},
        ],
        "count": 3,
        "next_page": "https://example.com/api/people?page=2&sort=name",
    },
    {
        "email": {
            "to": ["support@example.com"],
            "subject": "Re: Order #4471 - wrong size",
            "body": (
                "Hi,\n\nthanks for the quick reply. You wrote \"please send it back\", but the label "
                "was missing.\n\nCould you send a new one? I'm home until Friday.\n\nBest,\nAnna"
            ),
        },
        "tone": "friendly",
        "language": "en",
    },
    {
        "sentiment": "negative",
        "score": -0.71,
        "quotes": [
            "the app \"just stops\" after the update",
            "support said \"try again later\", twice",
            "I want my money back",
        ],
        "topics": {"stability": 3, "support": 2, "price": 1},
    },
    {
        "matrix": [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
        "labels": ["x", "y", "z"],
        "scale": 1.5,
        "note": "Rows first, then columns.",
    },
    {
        "recipe": "Pancakes",
        "servings": 4,
        "ingredients": [
            {"name": "flour", "amount": 250, "unit": "g"},
            {"name": "milk", "amount": 500, "unit": "ml"},
            {"name": "eggs", "amount": 2, "unit": ""},
        ],
        "steps": [
            "Mix flour, milk and eggs.",
            "Let it rest for 15 minutes; don't skip this.",
            "Bake in a hot pan, 1-2 minutes on each side.",
        ],
    },
    {
        "review": {
            "file": "app/cart.js",
            "comments": [
                {
                    "line": 42,
                    "severity": "high",
                    "message": 'Use `===` here, because `"0" == false` is true.',
                    "suggestion": 'if (item.id === "0") {\n  return null;\n}',
                },
                {
                    "line": 77,
                    "severity": "low",
                    "message": "This loop can be a map().",
                    "suggestion": "const names = items.map((i) => i.name);",
                },
            ],
            "approved": False,
        }
    },
    {
        "html": '<a class="btn primary" href="/buy?id=7">Buy now</a>',
        "css": ".btn { color: #fff; padding: 4px 8px; }",
        "title": "Button, version 2",
    },
    {
        "podsumowanie": "Klient zapytał o „termin dostawy”, a sprzedawca odpisał: jutro.",
        "zadania": ["Wysłać ofertę", "Zadzwonić do pana Żaka"],
        "pilne": True,
        "kwota": 12999.99,
    },
    {
        "sql": "SELECT name, count(*) AS n FROM users WHERE city = 'Paris' GROUP BY name;",
        "explanation": "Counts the users in Paris, one row for each name.",
        "tables": ["users"],
        "safe": True,
    },
    {
        "plan": [
            {"step": 1, "action": "open", "target": "settings", "done": True},
            {"step": 2, "action": "click", "target": 'button "Save"', "done": False},
            {"step": 3, "action": "wait", "target": None, "seconds": 2.5, "done": False},
        ],
        "status": "running",
    },
    {
        "speech": 'She asked: "Are you sure?" He nodded. "Yes," he said, "quite sure."',
        "characters": ["She", "He"],
        "mood": "calm",
    },
    {
        "config": {
            "retries": 3,
            "timeout": 30,
            "hosts": ["10.0.0.1:8080", "10.0.0.2:8080"],
            "features": {"cache": True, "beta": False, "limit": None},
        },
        "version": "2.4.1",
        "changed_at": "2026-01-19T08:15:00Z",
    },
    {
        "message": "",
        "items": [],
        "extra": {},
        "empty": None,
        "zero": 0,
        "text": " ",
    },
    ["apples", "pears", "plums, dried", 'the "good" bread', "milk"],
    [
        {"id": 1, "label": "cat", "box": [12, 40, 220, 310], "score": 0.98},
        {"id": 2, "label": "dog", "box": [230, 55, 480, 330], "score": 0.91},
        {"id": 3, "label": "ball", "box": [300, 300, 340, 338], "score": 0.47},
    ],
]

HELD_OUT = [
    {
        "tool": "book_table",
        "parameters": {
            "restaurant": "Pod Aniołami",
            "guests": 4,
            "time": "19:45",
            "outside": False,
            "budget": 320.75,
        },
    },
    {
        "film": "Paper Boats",
        "director": {"name": "Ines Duarte", "films": 7, "country": "Portugal"},
        "plot": 'Two sisters find a map. "It ends at the river," one says, but the river is gone.',
        "keywords": ["drama", "family", "coming of age"],
        "minutes": 104,
        "released": True,
        "sequel": None,
    },
    {
        "thought": 'They said "not too expensive", which I read as below 100 euros.',
        "choice": "Hotel Mirador",
        "certainty": 0.67,
        "others": [
            {"name": "Casa Azul", "reason": "It's closer, but there is no lift."},
            {"name": "Hostel 21", "reason": "Cheap; loud at night."},
        ],
    },
    {
        "file": "lib/parse.js",
        "patch": (
            "function parse(text) {\n  const parts = text.split(\",\");\n"
            '  if (parts[0] === "") {\n    throw new Error("empty input");\n  }\n'
            '  return { first: parts[0], rest: parts.slice(1), kind: "list" };\n}\n'
        ),
        "line": 18,
    },
    {
        "order": {
            "id": "A-20931",
            "customer": {"name": "Jürgen Weiß", "vip": True},
            "products": [
                {"sku": "TV-55", "title": 'TV 55" OLED, wall mount', "qty": 1, "price": 1199.0},
                {"sku": "HD-02", "title": "HDMI cable, 2 m", "qty": 3, "price": 9.99},
            ],
            "shipping": {"method": "courier", "price": 0},
            "total": 1228.97,
        }
    },
    {
        "cards": [
            {
                "front": 'What is the plural of "mouse"?',
                "back": "mice",
                "hints": ["irregular", 'like "louse" and "lice"'],
            },
            {
                "front": 'Translate: "Good night, everyone!"',
                "back": "Dobranoc wszystkim!",
                "hints": [],
            },
        ],
        "deck": "English, unit 3",
    },
    {
        "theorem": "For all $n \\in \\mathbb{N}$: $\\sum_{k=1}^{n} k = \\frac{n(n+1)}{2}$",
        "proof": [
            "Base case: $n = 1$ gives $1 = \\frac{1 \\times 2}{2}$.",
            "Step: add $n + 1$ on both sides, then factor; $\\therefore$ it holds.",
        ],
        "difficulty": "easy",
    },
    {
        "backup": "D:\\backups\\2026\\march\\db.tar",
        "log": "C:\\temp\\run\\backup.log",
        "exclude": ["\\.tmp$", "^cache/.*\\.bin$"],
        "ok": True,
    },
    {
        "id": "msg_77",
        "role": "assistant",
        "calls": [
            {
                "name": "update_row",
                "input": '{"table": "users", "id": 17, "set": {"city": "Porto", "tags": ["new", "eu"]}}',
            }
        ],
        "text": "I will update the row now.",
    },
    {
        "contacts": [
            {"first": "Ewa", "last": "Lis", "phone": "+48 600 100 200", "groups": ["family"]},
            {"first": "D'Angelo", "last": "Reed", "phone": None, "groups": []},
            {"first": "山田", "last": "太郎", "phone": "+81 3 1234 5678", "groups": ["work", "tokyo"]},
        ],
        "total": 3,
        "source": "https://example.org/export.csv?from=2026-01-01&to=2026-02-01",
    },
    {
        "reply": {
            "subject": "Your complaint (ticket 8812)",
            "text": (
                "Dear Mr. Novak,\n\nwe are sorry. The driver noted \"nobody at home\", although you "
                "were there.\n\nWe'll deliver it tomorrow, free of charge.\n\nKind regards"
            ),
            "cc": [],
        },
        "refund": False,
        "priority": 2,
    },
    {
        "overall": "mixed",
        "stars": 3,
        "pros": ["battery lasts \"forever\"", "light, thin", "good price"],
        "cons": ["speakers sound \"tinny\"", "it's slow with games"],
        "by_topic": {"battery": 0.9, "sound": -0.6, "speed": -0.3},
    },
    {
        "table": [["Q1", 120, 98.5], ["Q2", 134, 101.2], ["Q3", 128, 99.9]],
        "columns": ["quarter", "units", "index"],
        "checked": True,
    },
    {
        "workout": "Full body A",
        "exercises": [
            {"name": "Squat", "sets": 3, "reps": "8-10", "weight": 60},
            {"name": "Bench press", "sets": 3, "reps": "6-8", "weight": 52.5},
            {"name": "Row", "sets": 3, "reps": "10", "weight": None},
        ],
        "notes": ["Warm up first, 5 minutes.", "Stop if it hurts; don't push through pain."],
    },
    {
        "findings": [
            {
                "rule": "no-eval",
                "place": "utils/run.js:9",
                "text": 'Do not call `eval("2 + 2")`, not even in tests.',
                "fix": 'const sum = add(2, 2);\nconsole.log("sum:", sum);',
            },
            {
                "rule": "unused",
                "place": "utils/run.js:31",
                "text": "The variable tmp is never read.",
                "fix": "",
            },
        ],
        "passed": False,
    },
    {
        "svg": '<rect x="10" y="20" width="100" height="50" fill="#0af"/>',
        "alt": "A blue box, 100 by 50",
        "style": "rect { stroke: none; }",
    },
    {
        "résumé": "Le client a dit « d'accord », puis il a signé.",
        "tâches": ["Préparer le contrat", "Appeler M. Léger à 15 h"],
        "montant": 4500.5,
        "urgent": False,
    },
    {
        "query": "UPDATE orders SET state = 'sent' WHERE id IN (3, 5, 8);",
        "rows": 3,
        "warnings": ["No backup was made.", 'Column "state" has no index.'],
        "dry_run": True,
    },
    {
        "tasks": [
            {"id": "t1", "title": "Write the draft", "after": [], "hours": 3},
            {"id": "t2", "title": 'Ask Tom about "phase 2"', "after": ["t1"], "hours": 0.5},
            {"id": "t3", "title": "Publish", "after": ["t1", "t2"], "hours": 1},
        ],
        "deadline": "2026-06-30",
    },
    {
        "scene": '"Wait," she whispered. "Did you hear that?" The door moved, slowly.',
        "sounds": ["creak", "wind"],
        "tension": 8,
    },
    {
        "server": {
            "port": 8443,
            "tls": True,
            "allowed": ["127.0.0.1", "::1"],
            "limits": {"body": 1048576, "rate": 20.5, "burst": None},
        },
        "name": "edge-02",
        "since": "2025-11-03T22:41:09+01:00",
    },
    {"result": None, "errors": [], "meta": {}, "count": 0, "hint": "", "ok": False},
    ["red", "dark blue", 'so-called "gold"', "black, matte"],
    [
        {"t": 0.0, "speaker": "A", "words": "Hello, can you hear me?"},
        {"t": 2.4, "speaker": "B", "words": 'Yes. Did you say "ten" or "two"?'},
        {"t": 5.1, "speaker": "A", "words": "Ten. It's at ten o'clock."},
    ],
]
