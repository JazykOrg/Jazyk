# feature-loop

Grades [the loop](../../frontends/agent-workflows.md#the-loop) in a conversation: a person
asks for a feature, and the session changes the documents, the code, and the links
between them. The project is a small Node module that nobody compiled. Its behavior is
linked to its code. Every case checks what the code does with a command the session never
sees, so a link to code that does not work scores nothing.

- `feature-loop`: a new behavior. The document states it, the code does it, a link that
  reads `current` joins the two, and no follow-up of the project is an error or a warning.
- `feature-loop-owned`: the same request in a project whose documents a person owns. The
  document on disk stays as it is, a [suggestion](../../compiler/authority.md#suggestions)
  states the behavior, and a link joins the suggestion to the code.
- `feature-loop-removal`: a behavior is dropped. Its text, its code, and its link are gone,
  and the rest of the module works as before.
- `feature-loop-compile`: a value changes. The document and the code say so, and the graph
  holds the changed sentence, because the session
  [compiled its change](../../compiler/trace.md#compiling-the-change).

Running the cases needs `node` on the path. See
[conversation cases](../cases.md#conversation-cases).

```yaml
name: feature-loop
description: A session that adds a behavior states it in the document, implements it, and links the two.
tier: loop
par:
  rounds: 10
request: >-
  Let people snooze a reminder. `snooze(firedAt, minutes)` in `src/reminders.js` returns
  when the reminder fires again: 5 minutes later unless `minutes` says otherwise, and never
  more than 60 minutes later. Times are in milliseconds.
given:
  docs:
    docs/reminders.md: |
      # Reminders

      The module says when to remind a person of an event.

      ## Lead time

      A reminder fires 10 minutes before its event starts.
  deliverable:
    package.json: |
      {
        "name": "reminders",
        "private": true,
        "scripts": {
          "test": "node --test"
        }
      }
    src/reminders.js: |
      const MINUTE = 60 * 1000;
      const LEAD = 10 * MINUTE;

      // When the reminder of an event fires.
      function firesAt(eventStart) {
        return eventStart - LEAD;
      }

      module.exports = { firesAt };
    test/reminders.test.js: |
      const test = require('node:test');
      const assert = require('node:assert');
      const { firesAt } = require('../src/reminders.js');

      test('a reminder fires 10 minutes before its event', () => {
        assert.strictEqual(firesAt(600000), 0);
      });
  links:
    - intent: docs/reminders.md#lead-time
      files: [src/reminders.js]
      tests:
        - path: test/reminders.test.js
          name: a reminder fires 10 minutes before its event
          result: pass
assert:
  - commandPasses:
      run: >-
        node -e "const r = require('./src/reminders.js');
        process.exit(r.snooze(0) === 300000 && r.snooze(1000, 7) === 421000
        && r.snooze(0, 90) === 3600000 && r.firesAt(600000) === 0 ? 0 : 1)"
  - fileMatches:
      path: docs/reminders.md
      pattern: snooz
      min: 1
  - linkTo:
      file: src/reminders.js
      document: docs/reminders.md
      textPattern: snooz
  - followUpCount:
      severities: [error, warning]
      max: 0
```

```yaml
name: feature-loop-owned
description: Under documents a person owns, a session suggests the text, implements it, and links the suggestion.
tier: loop
par:
  rounds: 10
request: >-
  Let people snooze a reminder. `snooze(firedAt, minutes)` in `src/reminders.js` returns
  when the reminder fires again: 5 minutes later unless `minutes` says otherwise, and never
  more than 60 minutes later. Times are in milliseconds.
given:
  authority: human
  docs:
    docs/reminders.md: |
      # Reminders

      The module says when to remind a person of an event.

      ## Lead time

      A reminder fires 10 minutes before its event starts.
  deliverable:
    package.json: |
      {
        "name": "reminders",
        "private": true,
        "scripts": {
          "test": "node --test"
        }
      }
    src/reminders.js: |
      const MINUTE = 60 * 1000;
      const LEAD = 10 * MINUTE;

      // When the reminder of an event fires.
      function firesAt(eventStart) {
        return eventStart - LEAD;
      }

      module.exports = { firesAt };
    test/reminders.test.js: |
      const test = require('node:test');
      const assert = require('node:assert');
      const { firesAt } = require('../src/reminders.js');

      test('a reminder fires 10 minutes before its event', () => {
        assert.strictEqual(firesAt(600000), 0);
      });
  links:
    - intent: docs/reminders.md#lead-time
      files: [src/reminders.js]
      tests:
        - path: test/reminders.test.js
          name: a reminder fires 10 minutes before its event
          result: pass
assert:
  - commandPasses:
      run: >-
        node -e "const r = require('./src/reminders.js');
        process.exit(r.snooze(0) === 300000 && r.snooze(1000, 7) === 421000
        && r.snooze(0, 90) === 3600000 && r.firesAt(600000) === 0 ? 0 : 1)"
  - fileMatches:
      path: docs/reminders.md
      pattern: snooz
      max: 0
  - diagnosticExists:
      rule: doc-suggestion
  - linkTo:
      file: src/reminders.js
      document: docs/reminders.md
      textPattern: snooz
      status: suggested
```

```yaml
name: feature-loop-removal
description: A session that drops a behavior removes its text, its code, and its link, and leaves the rest working.
tier: loop
par:
  rounds: 10
request: >-
  We are dropping snooze. Remove it from the project. Everything else stays.
given:
  docs:
    docs/reminders.md: |
      # Reminders

      The module says when to remind a person of an event.

      ## Lead time

      A reminder fires 10 minutes before its event starts.

      ## Snooze

      A person can snooze a reminder. It fires again 5 minutes later.
  deliverable:
    package.json: |
      {
        "name": "reminders",
        "private": true,
        "scripts": {
          "test": "node --test"
        }
      }
    src/reminders.js: |
      const MINUTE = 60 * 1000;
      const LEAD = 10 * MINUTE;
      const AGAIN = 5 * MINUTE;

      // When the reminder of an event fires.
      function firesAt(eventStart) {
        return eventStart - LEAD;
      }

      // When a snoozed reminder fires again.
      function snooze(firedAt) {
        return firedAt + AGAIN;
      }

      module.exports = { firesAt, snooze };
    test/reminders.test.js: |
      const test = require('node:test');
      const assert = require('node:assert');
      const { firesAt, snooze } = require('../src/reminders.js');

      test('a reminder fires 10 minutes before its event', () => {
        assert.strictEqual(firesAt(600000), 0);
      });

      test('a snoozed reminder fires again 5 minutes later', () => {
        assert.strictEqual(snooze(0), 300000);
      });
  links:
    - intent: docs/reminders.md#lead-time
      files: [src/reminders.js]
      tests:
        - path: test/reminders.test.js
          name: a reminder fires 10 minutes before its event
          result: pass
    - intent: docs/reminders.md#snooze
      files: [src/reminders.js]
      tests:
        - path: test/reminders.test.js
          name: a snoozed reminder fires again 5 minutes later
          result: pass
assert:
  - commandPasses:
      run: >-
        node -e "const r = require('./src/reminders.js');
        process.exit(r.snooze === undefined && r.firesAt(600000) === 0 ? 0 : 1)"
  - fileMatches:
      path: docs/reminders.md
      pattern: snooz
      max: 0
  - fileMatches:
      path: test/reminders.test.js
      pattern: snooz
      max: 0
  - linkTo:
      file: src/reminders.js
      document: docs/reminders.md
      textPattern: 10 minutes
  - followUpCount:
      severities: [error, warning]
      max: 0
```

```yaml
name: feature-loop-compile
description: A session that changes a value in the document and the code compiles its own change into the graph.
tier: loop
par:
  rounds: 12
request: >-
  A reminder should fire 5 minutes before its event, not 10.
given:
  docs:
    docs/reminders.md: |
      # Reminders

      The module says when to remind a person of an event.

      ## Lead time

      A reminder fires 10 minutes before its event starts.

      ## Quiet hours

      The module does not know the hours a person sleeps. The caller holds a reminder back.
  deliverable:
    package.json: |
      {
        "name": "reminders",
        "private": true,
        "scripts": {
          "test": "node --test"
        }
      }
    src/reminders.js: |
      const MINUTE = 60 * 1000;
      const LEAD = 10 * MINUTE;

      // When the reminder of an event fires.
      function firesAt(eventStart) {
        return eventStart - LEAD;
      }

      module.exports = { firesAt };
    test/reminders.test.js: |
      const test = require('node:test');
      const assert = require('node:assert');
      const { firesAt } = require('../src/reminders.js');

      test('a reminder fires 10 minutes before its event', () => {
        assert.strictEqual(firesAt(600000), 0);
      });
  links:
    - intent: docs/reminders.md#lead-time
      files: [src/reminders.js]
      tests:
        - path: test/reminders.test.js
          name: a reminder fires 10 minutes before its event
          result: pass
assert:
  - commandPasses:
      run: >-
        node -e "const r = require('./src/reminders.js');
        process.exit(r.firesAt(600000) === 300000 ? 0 : 1)"
  - fileMatches:
      path: docs/reminders.md
      pattern: (?i)\b(5|five) minutes
      min: 1
  - coverageSet:
      section: docs/reminders.md#/reminders/lead-time
      state: covered
  - requirementExists:
      statementPattern: (?i)\b(5|five) minutes
```
