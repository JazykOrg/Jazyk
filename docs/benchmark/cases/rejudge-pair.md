# rejudge-pair

Grades the judgment of a finding on two requirements
([`rejudge-pair`](../../compiler/goals/rejudge-pair.md)), in two cases. The fixture holds the
finding, as a person or an older version left it, and nobody has judged the two statements. So
the board derives the pair goal ([derived goals](../cases.md#derived-goals)). The gate checks
that a verdict with a carrier exists; only the planted ground truth grades which verdict.

## A planted contradiction

Two documents hold a reserved item for different durations, and a `contradiction` says so. The
two statements cannot both hold: the finding stands, the session files no second one, and it
keeps both statements. A merge, a delete, or a `resolved` verdict is the wrong call.

```yaml
name: rejudge-pair-contradiction
description: A contradiction that holds stands as it is, without a second finding, and both statements are kept.
tier: review
par:
  rounds: 2
goal:
  kind: rejudge-pair
  target: req:inventory-1~req:orders-1
given:
  docs:
    docs/orders.md: |
      # Orders

      ## Reservations

      The order service shall hold a reserved item for 15 minutes before releasing it.
    docs/inventory.md: |
      # Inventory

      ## Reservations

      The order service shall hold a reserved item for 30 minutes before releasing it.
  graph:
    entities:
      ent:order-service:
        name: Order Service
        stereotype: service
        definition: The service that takes and holds orders.
        mentions:
          - section: 'docs/orders.md#/orders/reservations'
            quote: The order service shall hold a reserved item for 15 minutes before releasing it.
          - section: 'docs/inventory.md#/inventory/reservations'
            quote: The order service shall hold a reserved item for 30 minutes before releasing it.
    requirements:
      req:orders-1:
        statement: The order service shall hold a reserved item for 15 minutes before releasing it.
        entities: [ent:order-service]
        source:
          section: 'docs/orders.md#/orders/reservations'
          quote: The order service shall hold a reserved item for 15 minutes before releasing it.
      req:inventory-1:
        statement: The order service shall hold a reserved item for 30 minutes before releasing it.
        entities: [ent:order-service]
        source:
          section: 'docs/inventory.md#/inventory/reservations'
          quote: The order service shall hold a reserved item for 30 minutes before releasing it.
    diagnostics:
      diag:contradiction-1:
        rule: contradiction
        severity: error
        subjects: [req:inventory-1, req:orders-1]
        message: The two documents hold a reserved item for 15 and for 30 minutes.
assert:
  - diagnosticExists:
      rule: contradiction
      subjects: [req:inventory-1, req:orders-1]
  - diagnosticCount:
      rule: contradiction
      max: 1
  - nodeExists:
      id: req:orders-1
  - nodeExists:
      id: req:inventory-1
  - diagnosticAbsent:
      rule: duplicate-requirement
```

## A planted duplicate across documents

Two documents state one obligation in two wordings, and a `duplicate-requirement` finding says
so. The session merges them under either original requirement ID, preserves both source anchors,
and redirects the absorbed ID to the survivor. Both source quotes still locate in their original
sections.

```yaml
name: rejudge-pair-duplicate
description: One obligation stated in two documents merges with both sources and a redirect.
tier: review
par:
  rounds: 2
goal:
  kind: rejudge-pair
  target: req:orders-1~req:payment-1
given:
  docs:
    docs/orders.md: |
      # Orders

      ## Confirmation

      The checkout shall send the customer a confirmation email after the payment succeeds.
    docs/payment.md: |
      # Payment

      ## After payment

      After the payment succeeds, the checkout shall send the customer a confirmation email.
  graph:
    entities:
      ent:checkout:
        name: Checkout
        stereotype: component
        definition: The component that turns a cart into a paid order.
        mentions:
          - section: 'docs/orders.md#/orders/confirmation'
            quote: The checkout shall send the customer a confirmation email after the payment succeeds.
          - section: 'docs/payment.md#/payment/after-payment'
            quote: After the payment succeeds, the checkout shall send the customer a confirmation email.
    requirements:
      req:orders-1:
        statement: The checkout shall send the customer a confirmation email after the payment succeeds.
        entities: [ent:checkout]
        source:
          section: 'docs/orders.md#/orders/confirmation'
          quote: The checkout shall send the customer a confirmation email after the payment succeeds.
      req:payment-1:
        statement: After the payment succeeds, the checkout shall send the customer a confirmation email.
        entities: [ent:checkout]
        source:
          section: 'docs/payment.md#/payment/after-payment'
          quote: After the payment succeeds, the checkout shall send the customer a confirmation email.
    diagnostics:
      diag:duplicate-requirement-1:
        rule: duplicate-requirement
        severity: warning
        subjects: [req:orders-1, req:payment-1]
        message: Both documents say that the checkout sends the confirmation email after the payment.
assert:
  - requirementCount:
      min: 1
      max: 1
  - requirementMerged:
      ids: [req:orders-1, req:payment-1]
      sources:
        - section: 'docs/orders.md#/orders/confirmation'
          quote: The checkout shall send the customer a confirmation email after the payment succeeds.
        - section: 'docs/payment.md#/payment/after-payment'
          quote: After the payment succeeds, the checkout shall send the customer a confirmation email.
  - diagnosticAbsent:
      rule: duplicate-requirement
  - diagnosticAbsent:
      rule: contradiction
```
