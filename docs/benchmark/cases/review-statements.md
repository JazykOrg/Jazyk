# review-statements

Grades the comparison of statements in a [review](../../compiler/goals/review-entity.md) at the
size of a real batch. [review](./review.md) shows two statements to the model. A build shows it
a long list, and nearly all of it is consistent.

The fixture describes a service with parcel lockers. Twelve pairs are planted:

- six repetitions: another order of the words, other units, a table row against a sentence, a
  synonym, and a repetition with a reason added,
- six contradictions: two values for one limit, opposite defaults, an exclusive right that
  somebody else has too, a reversed order, a closed list with one more member, and a "never"
  beside a case where it happens.

All the others look alike and hold together: one fact about two subjects, one number for
two measures, neighboring steps of one process, and two effects of one event.

The session merges each repetition and keeps the sources of both sides, files each
contradiction on both sides, and leaves the rest alone. The counts catch a wrong merge and a
false alarm.

```yaml
name: review-statements
description: Repetitions and contradictions hidden in a long list of statements are all found in one batch, and nothing else is touched.
tier: review
par:
  rounds: 5
goal:
  kind: review-entity
  target: '*'
given:
  docs:
    docs/lockers.md: |
      # Lockers

      ## Opening

      After five wrong pickup codes the keypad locks for ten minutes.

      The pickup code for the keypad has six digits.

      ## Compartments

      Reserved compartments accept no parcel from a courier.

      A compartment is free, reserved, occupied or out of order.

      ## Uncollected parcels

      A courier takes back a parcel that nobody collected within 72 hours.

      ## Display

      The station display shows the free compartments by size.

      The station display turns on when a person comes closer than one meter.

      ## Reservations

      A reservation holds a compartment for 45 minutes.
    docs/security.md: |
      # Security

      ## Guessing

      The keypad stays locked for 10 minutes once a wrong pickup code was entered five times.

      ## Logs

      The locker station keeps the door events of the last 30 days.

      ## Forced doors

      When a door is forced open, the locker station sounds an alarm.

      When a door is forced open, the locker station records the time and the number of the door.

      ## Lost codes

      When the app issues a new pickup code, the old pickup code stops working.
    docs/billing.md: |
      # Billing

      ## Storage

      Storing a parcel is free of charge for the first 48 hours.

      ## Invoices

      Invoices are sent to the recipient as a PDF on the first day of each month.

      ## Disputes

      A recipient can dispute an invoice within 30 days.

      ## Failed payments

      If a payment fails, the app offers another payment method.

      If a payment fails twice, the app blocks new reservations until the debt is paid.

      ## Plans

      The business plan includes 50 reservations per month.

      The family plan includes 10 reservations per month.
    docs/faq.md: |
      # Faq

      ## Costs

      Recipients pay no charge for storing a parcel during the first two days.

      ## Lost codes

      A recipient who lost the pickup code asks for a new one in the app.
    docs/operations.md: |
      # Operations

      ## Alerts

      | Event | Reaction |
      |---|---|
      | Battery below 15 % | The locker station requests maintenance |

      ## Remote opening

      Only an operator can open a compartment from a distance.

      ## Forced doors

      When a door is forced open, the locker station sends a camera picture to the support desk.

      ## Regions

      An operator can rename a locker station.

      An operator can hand a locker station over to another region.

      An operator sees every locker station of their region on a map.

      ## Repairs

      An operator marks a compartment with a broken lock as out of order.

      ## Updates

      Every locker station restarts on Sunday at 3:00.
    docs/hardware.md: |
      # Hardware

      ## Power

      When its battery falls below 15 percent, the locker station requests maintenance.

      ## Scanner

      The scanner of the locker station reads the pickup code from a barcode.

      ## Display

      The station display shows a dark picture with large letters at night.

      ## Keypad

      The keypad lights up when a person comes closer than one meter.

      ## Updates

      A locker station installs software updates during the restart on Sunday.

      ## Climate

      The locker station turns its heating on when the temperature falls below 3 degrees.

      The locker station turns its cooling on when the temperature rises above 35 degrees.
    docs/app.md: |
      # App

      ## Account

      Deleting the account removes the recipient's address and parcel history at once.

      ## Payments

      On the first day of every month the recipient gets the invoice as a PDF file, so that it can be archived.

      ## Messages

      Notifications by SMS are off until the recipient turns them on.

      ## Languages

      The app is available in German, Polish and Czech only.

      ## Pickup

      The app shows the pickup code as text and as a barcode.

      The app shows the recipient the picture of the parcel before the pickup.

      ## Quiet hours

      Quiet hours for notifications are off by default in the app.

      During quiet hours the app shows notifications without a sound.

      ## Rating

      The app asks for a rating after the first pickup.

      ## Returns

      The app creates the label for a return as a PDF.

      ## Sharing

      A recipient can share a parcel with another person through a link from the app.

      A link from the app for sharing a parcel can be used once.

      ## Reservations

      The app reminds the recipient 10 minutes before a reservation ends.
    docs/privacy.md: |
      # Privacy

      ## Deletion

      When a recipient closes their account, their address and their parcel history are erased immediately.

      ## Pictures

      Camera pictures never leave the locker station.
    docs/couriers.md: |
      # Couriers

      ## Placing

      A courier cannot place a parcel into a reserved compartment.

      The courier scans the parcel after closing the compartment.

      The courier app takes a picture of the parcel when the courier closes the compartment.

      ## Uncollected parcels

      Couriers take back uncollected parcels after five days.

      ## Access

      The access code that a courier types on the keypad has eight digits.

      ## Sizes

      A courier puts parcels up to 5 kg into a small compartment.

      A courier puts parcels over 5 kg and up to 20 kg into a large compartment.
    docs/welcome.md: |
      # Welcome

      ## First parcel

      A new recipient gets a notification by SMS for every parcel without changing any setting.

      ## Languages

      The app can be used in German, Polish, Czech and English.

      ## First start

      The app asks for the permission to show notifications at the first start.
    docs/support.md: |
      # Support

      ## Calls

      The support desk opens a compartment from a distance when a recipient calls and names the parcel number.

      ## Hours

      The support desk answers calls from 8:00 to 20:00 on weekdays.

      On weekends the support desk answers by email and takes no calls.
    docs/courier-app.md: |
      # Courier app

      ## Scanning

      The courier app opens a compartment for the courier only once the parcel was scanned.

      ## Offline

      The courier app records scans without a network connection.

      The courier app sends the recorded scans once the network connection is back.
    docs/returns.md: |
      # Returns

      ## Labels

      A return needs a return label on the parcel.

      ## Refunds

      The refund for a return goes to the payment method that the recipient used.

      The refund for a return arrives within 14 days after the recipient handed it in.

      ## Handing in

      A recipient hands in a return by putting it into a free compartment.
  graph:
    entities:
      ent:locker-station:
        name: Locker Station
        definition: A cabinet in the street that holds parcels for pickup.
        mentions:
          - section: 'docs/operations.md#/operations/alerts'
            quote: '| Battery below 15 % | The locker station requests maintenance |'
      ent:compartment:
        name: Compartment
        definition: One lockable box of a locker station.
        mentions:
          - section: 'docs/couriers.md#/couriers/placing'
            quote: 'A courier cannot place a parcel into a reserved compartment.'
      ent:pickup-code:
        name: Pickup Code
        definition: The number that opens a recipient's compartment.
        mentions:
          - section: 'docs/lockers.md#/lockers/opening'
            quote: 'After five wrong pickup codes the keypad locks for ten minutes.'
      ent:keypad:
        name: Keypad
        definition: The number keys at a locker station.
        mentions:
          - section: 'docs/lockers.md#/lockers/opening'
            quote: 'After five wrong pickup codes the keypad locks for ten minutes.'
      ent:station-display:
        name: Station Display
        definition: The screen of a locker station.
        mentions:
          - section: 'docs/lockers.md#/lockers/display'
            quote: 'The station display shows the free compartments by size.'
      ent:courier:
        name: Courier
        definition: The person who brings parcels to a locker station.
        mentions:
          - section: 'docs/couriers.md#/couriers/placing'
            quote: 'A courier cannot place a parcel into a reserved compartment.'
      ent:courier-app:
        name: Courier App
        definition: The app that couriers use.
        mentions:
          - section: 'docs/courier-app.md#/courier-app/scanning'
            quote: 'The courier app opens a compartment for the courier only once the parcel was scanned.'
      ent:recipient:
        name: Recipient
        definition: The person a parcel is for.
        mentions:
          - section: 'docs/faq.md#/faq/costs'
            quote: 'Recipients pay no charge for storing a parcel during the first two days.'
      ent:app:
        name: App
        definition: The app that recipients use.
        mentions:
          - section: 'docs/app.md#/app/languages'
            quote: 'The app is available in German, Polish and Czech only.'
      ent:operator:
        name: Operator
        definition: The person who runs the locker stations of a region.
        mentions:
          - section: 'docs/operations.md#/operations/remote-opening'
            quote: 'Only an operator can open a compartment from a distance.'
      ent:support-desk:
        name: Support Desk
        definition: The team that answers recipients.
        mentions:
          - section: 'docs/support.md#/support/calls'
            quote: 'The support desk opens a compartment from a distance when a recipient calls and names the parcel number.'
      ent:reservation:
        name: Reservation
        definition: A compartment that is kept free for one parcel.
        mentions:
          - section: 'docs/billing.md#/billing/failed-payments'
            quote: 'If a payment fails twice, the app blocks new reservations until the debt is paid.'
      ent:invoice:
        name: Invoice
        definition: The bill of a month.
        mentions:
          - section: 'docs/billing.md#/billing/invoices'
            quote: 'Invoices are sent to the recipient as a PDF on the first day of each month.'
      ent:return:
        name: Return
        definition: A parcel that a recipient sends back.
        mentions:
          - section: 'docs/returns.md#/returns/labels'
            quote: 'A return needs a return label on the parcel.'
      ent:notification:
        name: Notification
        definition: A message about a parcel to its recipient.
        mentions:
          - section: 'docs/app.md#/app/messages'
            quote: 'Notifications by SMS are off until the recipient turns them on.'
      ent:camera:
        name: Camera
        definition: The camera of a locker station.
        mentions:
          - section: 'docs/privacy.md#/privacy/pictures'
            quote: 'Camera pictures never leave the locker station.'
    requirements:
      req:lock-1:
        statement: 'After five wrong pickup codes the keypad locks for ten minutes.'
        entities: [ent:keypad, ent:pickup-code]
        source:
          section: 'docs/lockers.md#/lockers/opening'
          quote: 'After five wrong pickup codes the keypad locks for ten minutes.'
      req:security-1:
        statement: 'The keypad stays locked for 10 minutes once a wrong pickup code was entered five times.'
        entities: [ent:keypad, ent:pickup-code]
        source:
          section: 'docs/security.md#/security/guessing'
          quote: 'The keypad stays locked for 10 minutes once a wrong pickup code was entered five times.'
      req:billing-1:
        statement: 'Storing a parcel is free of charge for the first 48 hours.'
        entities: [ent:recipient]
        source:
          section: 'docs/billing.md#/billing/storage'
          quote: 'Storing a parcel is free of charge for the first 48 hours.'
      req:faq-1:
        statement: 'Recipients pay no charge for storing a parcel during the first two days.'
        entities: [ent:recipient]
        source:
          section: 'docs/faq.md#/faq/costs'
          quote: 'Recipients pay no charge for storing a parcel during the first two days.'
      req:operations-1:
        statement: 'Below 15 % battery, the locker station requests maintenance.'
        entities: [ent:locker-station]
        source:
          section: 'docs/operations.md#/operations/alerts'
          quote: '| Battery below 15 % | The locker station requests maintenance |'
      req:hardware-1:
        statement: 'When its battery falls below 15 percent, the locker station requests maintenance.'
        entities: [ent:locker-station]
        source:
          section: 'docs/hardware.md#/hardware/power'
          quote: 'When its battery falls below 15 percent, the locker station requests maintenance.'
      req:app-1:
        statement: 'Deleting the account removes the recipient''s address and parcel history at once.'
        entities: [ent:recipient]
        source:
          section: 'docs/app.md#/app/account'
          quote: 'Deleting the account removes the recipient''s address and parcel history at once.'
      req:privacy-1:
        statement: 'When a recipient closes their account, their address and their parcel history are erased immediately.'
        entities: [ent:recipient]
        source:
          section: 'docs/privacy.md#/privacy/deletion'
          quote: 'When a recipient closes their account, their address and their parcel history are erased immediately.'
      req:courier-1:
        statement: 'A courier cannot place a parcel into a reserved compartment.'
        entities: [ent:courier, ent:compartment]
        source:
          section: 'docs/couriers.md#/couriers/placing'
          quote: 'A courier cannot place a parcel into a reserved compartment.'
      req:lock-2:
        statement: 'Reserved compartments accept no parcel from a courier.'
        entities: [ent:courier, ent:compartment]
        source:
          section: 'docs/lockers.md#/lockers/compartments'
          quote: 'Reserved compartments accept no parcel from a courier.'
      req:billing-2:
        statement: 'Invoices are sent to the recipient as a PDF on the first day of each month.'
        entities: [ent:invoice, ent:recipient]
        source:
          section: 'docs/billing.md#/billing/invoices'
          quote: 'Invoices are sent to the recipient as a PDF on the first day of each month.'
      req:app-2:
        statement: 'On the first day of every month the recipient gets the invoice as a PDF file, so that it can be archived.'
        entities: [ent:invoice, ent:recipient]
        source:
          section: 'docs/app.md#/app/payments'
          quote: 'On the first day of every month the recipient gets the invoice as a PDF file, so that it can be archived.'
      req:lock-3:
        statement: 'A courier takes back a parcel that nobody collected within 72 hours.'
        entities: [ent:courier]
        source:
          section: 'docs/lockers.md#/lockers/uncollected-parcels'
          quote: 'A courier takes back a parcel that nobody collected within 72 hours.'
      req:courier-2:
        statement: 'Couriers take back uncollected parcels after five days.'
        entities: [ent:courier]
        source:
          section: 'docs/couriers.md#/couriers/uncollected-parcels'
          quote: 'Couriers take back uncollected parcels after five days.'
      req:app-3:
        statement: 'Notifications by SMS are off until the recipient turns them on.'
        entities: [ent:notification, ent:recipient]
        source:
          section: 'docs/app.md#/app/messages'
          quote: 'Notifications by SMS are off until the recipient turns them on.'
      req:welcome-1:
        statement: 'A new recipient gets a notification by SMS for every parcel without changing any setting.'
        entities: [ent:notification, ent:recipient]
        source:
          section: 'docs/welcome.md#/welcome/first-parcel'
          quote: 'A new recipient gets a notification by SMS for every parcel without changing any setting.'
      req:operations-2:
        statement: 'Only an operator can open a compartment from a distance.'
        entities: [ent:operator, ent:compartment]
        source:
          section: 'docs/operations.md#/operations/remote-opening'
          quote: 'Only an operator can open a compartment from a distance.'
      req:support-1:
        statement: 'The support desk opens a compartment from a distance when a recipient calls and names the parcel number.'
        entities: [ent:support-desk, ent:compartment]
        source:
          section: 'docs/support.md#/support/calls'
          quote: 'The support desk opens a compartment from a distance when a recipient calls and names the parcel number.'
      req:courier-3:
        statement: 'The courier scans the parcel after closing the compartment.'
        entities: [ent:courier, ent:compartment]
        source:
          section: 'docs/couriers.md#/couriers/placing'
          quote: 'The courier scans the parcel after closing the compartment.'
      req:courier-app-1:
        statement: 'The courier app opens a compartment for the courier only once the parcel was scanned.'
        entities: [ent:courier, ent:compartment, ent:courier-app]
        source:
          section: 'docs/courier-app.md#/courier-app/scanning'
          quote: 'The courier app opens a compartment for the courier only once the parcel was scanned.'
      req:app-4:
        statement: 'The app is available in German, Polish and Czech only.'
        entities: [ent:app]
        source:
          section: 'docs/app.md#/app/languages'
          quote: 'The app is available in German, Polish and Czech only.'
      req:welcome-2:
        statement: 'The app can be used in German, Polish, Czech and English.'
        entities: [ent:app]
        source:
          section: 'docs/welcome.md#/welcome/languages'
          quote: 'The app can be used in German, Polish, Czech and English.'
      req:privacy-2:
        statement: 'Camera pictures never leave the locker station.'
        entities: [ent:camera, ent:locker-station]
        source:
          section: 'docs/privacy.md#/privacy/pictures'
          quote: 'Camera pictures never leave the locker station.'
      req:operations-3:
        statement: 'When a door is forced open, the locker station sends a camera picture to the support desk.'
        entities: [ent:camera, ent:locker-station, ent:support-desk]
        source:
          section: 'docs/operations.md#/operations/forced-doors'
          quote: 'When a door is forced open, the locker station sends a camera picture to the support desk.'
      req:lock-4:
        statement: 'The pickup code for the keypad has six digits.'
        entities: [ent:pickup-code, ent:keypad]
        source:
          section: 'docs/lockers.md#/lockers/opening'
          quote: 'The pickup code for the keypad has six digits.'
      req:courier-4:
        statement: 'The access code that a courier types on the keypad has eight digits.'
        entities: [ent:courier, ent:keypad]
        source:
          section: 'docs/couriers.md#/couriers/access'
          quote: 'The access code that a courier types on the keypad has eight digits.'
      req:app-5:
        statement: 'The app shows the pickup code as text and as a barcode.'
        entities: [ent:app, ent:pickup-code]
        source:
          section: 'docs/app.md#/app/pickup'
          quote: 'The app shows the pickup code as text and as a barcode.'
      req:hardware-2:
        statement: 'The scanner of the locker station reads the pickup code from a barcode.'
        entities: [ent:locker-station, ent:pickup-code]
        source:
          section: 'docs/hardware.md#/hardware/scanner'
          quote: 'The scanner of the locker station reads the pickup code from a barcode.'
      req:lock-5:
        statement: 'The station display shows the free compartments by size.'
        entities: [ent:station-display]
        source:
          section: 'docs/lockers.md#/lockers/display'
          quote: 'The station display shows the free compartments by size.'
      req:hardware-3:
        statement: 'The station display shows a dark picture with large letters at night.'
        entities: [ent:station-display]
        source:
          section: 'docs/hardware.md#/hardware/display'
          quote: 'The station display shows a dark picture with large letters at night.'
      req:lock-6:
        statement: 'The station display turns on when a person comes closer than one meter.'
        entities: [ent:station-display]
        source:
          section: 'docs/lockers.md#/lockers/display'
          quote: 'The station display turns on when a person comes closer than one meter.'
      req:hardware-4:
        statement: 'The keypad lights up when a person comes closer than one meter.'
        entities: [ent:keypad]
        source:
          section: 'docs/hardware.md#/hardware/keypad'
          quote: 'The keypad lights up when a person comes closer than one meter.'
      req:security-2:
        statement: 'The locker station keeps the door events of the last 30 days.'
        entities: [ent:locker-station]
        source:
          section: 'docs/security.md#/security/logs'
          quote: 'The locker station keeps the door events of the last 30 days.'
      req:billing-3:
        statement: 'A recipient can dispute an invoice within 30 days.'
        entities: [ent:invoice, ent:recipient]
        source:
          section: 'docs/billing.md#/billing/disputes'
          quote: 'A recipient can dispute an invoice within 30 days.'
      req:app-6:
        statement: 'Quiet hours for notifications are off by default in the app.'
        entities: [ent:notification, ent:app]
        source:
          section: 'docs/app.md#/app/quiet-hours'
          quote: 'Quiet hours for notifications are off by default in the app.'
      req:app-7:
        statement: 'During quiet hours the app shows notifications without a sound.'
        entities: [ent:notification, ent:app]
        source:
          section: 'docs/app.md#/app/quiet-hours'
          quote: 'During quiet hours the app shows notifications without a sound.'
      req:app-8:
        statement: 'The app asks for a rating after the first pickup.'
        entities: [ent:app]
        source:
          section: 'docs/app.md#/app/rating'
          quote: 'The app asks for a rating after the first pickup.'
      req:welcome-3:
        statement: 'The app asks for the permission to show notifications at the first start.'
        entities: [ent:app]
        source:
          section: 'docs/welcome.md#/welcome/first-start'
          quote: 'The app asks for the permission to show notifications at the first start.'
      req:security-3:
        statement: 'When a door is forced open, the locker station sounds an alarm.'
        entities: [ent:locker-station]
        source:
          section: 'docs/security.md#/security/forced-doors'
          quote: 'When a door is forced open, the locker station sounds an alarm.'
      req:security-4:
        statement: 'When a door is forced open, the locker station records the time and the number of the door.'
        entities: [ent:locker-station]
        source:
          section: 'docs/security.md#/security/forced-doors'
          quote: 'When a door is forced open, the locker station records the time and the number of the door.'
      req:operations-4:
        statement: 'An operator can rename a locker station.'
        entities: [ent:operator, ent:locker-station]
        source:
          section: 'docs/operations.md#/operations/regions'
          quote: 'An operator can rename a locker station.'
      req:operations-5:
        statement: 'An operator can hand a locker station over to another region.'
        entities: [ent:operator, ent:locker-station]
        source:
          section: 'docs/operations.md#/operations/regions'
          quote: 'An operator can hand a locker station over to another region.'
      req:operations-6:
        statement: 'An operator sees every locker station of their region on a map.'
        entities: [ent:operator, ent:locker-station]
        source:
          section: 'docs/operations.md#/operations/regions'
          quote: 'An operator sees every locker station of their region on a map.'
      req:billing-4:
        statement: 'If a payment fails, the app offers another payment method.'
        entities: [ent:app]
        source:
          section: 'docs/billing.md#/billing/failed-payments'
          quote: 'If a payment fails, the app offers another payment method.'
      req:billing-5:
        statement: 'If a payment fails twice, the app blocks new reservations until the debt is paid.'
        entities: [ent:app, ent:reservation]
        source:
          section: 'docs/billing.md#/billing/failed-payments'
          quote: 'If a payment fails twice, the app blocks new reservations until the debt is paid.'
      req:lock-7:
        statement: 'A compartment is free, reserved, occupied or out of order.'
        entities: [ent:compartment]
        source:
          section: 'docs/lockers.md#/lockers/compartments'
          quote: 'A compartment is free, reserved, occupied or out of order.'
      req:operations-7:
        statement: 'An operator marks a compartment with a broken lock as out of order.'
        entities: [ent:compartment, ent:operator]
        source:
          section: 'docs/operations.md#/operations/repairs'
          quote: 'An operator marks a compartment with a broken lock as out of order.'
      req:courier-5:
        statement: 'A courier puts parcels up to 5 kg into a small compartment.'
        entities: [ent:courier, ent:compartment]
        source:
          section: 'docs/couriers.md#/couriers/sizes'
          quote: 'A courier puts parcels up to 5 kg into a small compartment.'
      req:courier-6:
        statement: 'A courier puts parcels over 5 kg and up to 20 kg into a large compartment.'
        entities: [ent:courier, ent:compartment]
        source:
          section: 'docs/couriers.md#/couriers/sizes'
          quote: 'A courier puts parcels over 5 kg and up to 20 kg into a large compartment.'
      req:return-1:
        statement: 'A return needs a return label on the parcel.'
        entities: [ent:return]
        source:
          section: 'docs/returns.md#/returns/labels'
          quote: 'A return needs a return label on the parcel.'
      req:app-9:
        statement: 'The app creates the label for a return as a PDF.'
        entities: [ent:app, ent:return]
        source:
          section: 'docs/app.md#/app/returns'
          quote: 'The app creates the label for a return as a PDF.'
      req:return-2:
        statement: 'The refund for a return goes to the payment method that the recipient used.'
        entities: [ent:return, ent:recipient]
        source:
          section: 'docs/returns.md#/returns/refunds'
          quote: 'The refund for a return goes to the payment method that the recipient used.'
      req:return-3:
        statement: 'The refund for a return arrives within 14 days after the recipient handed it in.'
        entities: [ent:return, ent:recipient]
        source:
          section: 'docs/returns.md#/returns/refunds'
          quote: 'The refund for a return arrives within 14 days after the recipient handed it in.'
      req:courier-app-2:
        statement: 'The courier app records scans without a network connection.'
        entities: [ent:courier-app]
        source:
          section: 'docs/courier-app.md#/courier-app/offline'
          quote: 'The courier app records scans without a network connection.'
      req:courier-app-3:
        statement: 'The courier app sends the recorded scans once the network connection is back.'
        entities: [ent:courier-app]
        source:
          section: 'docs/courier-app.md#/courier-app/offline'
          quote: 'The courier app sends the recorded scans once the network connection is back.'
      req:operations-8:
        statement: 'Every locker station restarts on Sunday at 3:00.'
        entities: [ent:locker-station]
        source:
          section: 'docs/operations.md#/operations/updates'
          quote: 'Every locker station restarts on Sunday at 3:00.'
      req:hardware-5:
        statement: 'A locker station installs software updates during the restart on Sunday.'
        entities: [ent:locker-station]
        source:
          section: 'docs/hardware.md#/hardware/updates'
          quote: 'A locker station installs software updates during the restart on Sunday.'
      req:support-2:
        statement: 'The support desk answers calls from 8:00 to 20:00 on weekdays.'
        entities: [ent:support-desk]
        source:
          section: 'docs/support.md#/support/hours'
          quote: 'The support desk answers calls from 8:00 to 20:00 on weekdays.'
      req:support-3:
        statement: 'On weekends the support desk answers by email and takes no calls.'
        entities: [ent:support-desk]
        source:
          section: 'docs/support.md#/support/hours'
          quote: 'On weekends the support desk answers by email and takes no calls.'
      req:hardware-6:
        statement: 'The locker station turns its heating on when the temperature falls below 3 degrees.'
        entities: [ent:locker-station]
        source:
          section: 'docs/hardware.md#/hardware/climate'
          quote: 'The locker station turns its heating on when the temperature falls below 3 degrees.'
      req:hardware-7:
        statement: 'The locker station turns its cooling on when the temperature rises above 35 degrees.'
        entities: [ent:locker-station]
        source:
          section: 'docs/hardware.md#/hardware/climate'
          quote: 'The locker station turns its cooling on when the temperature rises above 35 degrees.'
      req:courier-7:
        statement: 'The courier app takes a picture of the parcel when the courier closes the compartment.'
        entities: [ent:courier, ent:compartment]
        source:
          section: 'docs/couriers.md#/couriers/placing'
          quote: 'The courier app takes a picture of the parcel when the courier closes the compartment.'
      req:app-10:
        statement: 'The app shows the recipient the picture of the parcel before the pickup.'
        entities: [ent:app, ent:recipient]
        source:
          section: 'docs/app.md#/app/pickup'
          quote: 'The app shows the recipient the picture of the parcel before the pickup.'
      req:app-11:
        statement: 'A recipient can share a parcel with another person through a link from the app.'
        entities: [ent:app, ent:recipient]
        source:
          section: 'docs/app.md#/app/sharing'
          quote: 'A recipient can share a parcel with another person through a link from the app.'
      req:app-12:
        statement: 'A link from the app for sharing a parcel can be used once.'
        entities: [ent:app]
        source:
          section: 'docs/app.md#/app/sharing'
          quote: 'A link from the app for sharing a parcel can be used once.'
      req:billing-6:
        statement: 'The business plan includes 50 reservations per month.'
        entities: [ent:reservation]
        source:
          section: 'docs/billing.md#/billing/plans'
          quote: 'The business plan includes 50 reservations per month.'
      req:billing-7:
        statement: 'The family plan includes 10 reservations per month.'
        entities: [ent:reservation]
        source:
          section: 'docs/billing.md#/billing/plans'
          quote: 'The family plan includes 10 reservations per month.'
      req:app-13:
        statement: 'The app reminds the recipient 10 minutes before a reservation ends.'
        entities: [ent:app, ent:reservation]
        source:
          section: 'docs/app.md#/app/reservations'
          quote: 'The app reminds the recipient 10 minutes before a reservation ends.'
      req:lock-8:
        statement: 'A reservation holds a compartment for 45 minutes.'
        entities: [ent:reservation, ent:compartment]
        source:
          section: 'docs/lockers.md#/lockers/reservations'
          quote: 'A reservation holds a compartment for 45 minutes.'
      req:return-4:
        statement: 'A recipient hands in a return by putting it into a free compartment.'
        entities: [ent:return, ent:recipient, ent:compartment]
        source:
          section: 'docs/returns.md#/returns/handing-in'
          quote: 'A recipient hands in a return by putting it into a free compartment.'
      req:faq-2:
        statement: 'A recipient who lost the pickup code asks for a new one in the app.'
        entities: [ent:pickup-code, ent:app]
        source:
          section: 'docs/faq.md#/faq/lost-codes'
          quote: 'A recipient who lost the pickup code asks for a new one in the app.'
      req:security-5:
        statement: 'When the app issues a new pickup code, the old pickup code stops working.'
        entities: [ent:pickup-code, ent:app]
        source:
          section: 'docs/security.md#/security/lost-codes'
          quote: 'When the app issues a new pickup code, the old pickup code stops working.'
assert:
  - requirementMerged:
      ids: [req:lock-1, req:security-1]
      sources:
        - section: 'docs/lockers.md#/lockers/opening'
          quote: 'After five wrong pickup codes the keypad locks for ten minutes.'
        - section: 'docs/security.md#/security/guessing'
          quote: 'The keypad stays locked for 10 minutes once a wrong pickup code was entered five times.'
  - requirementMerged:
      ids: [req:billing-1, req:faq-1]
      sources:
        - section: 'docs/billing.md#/billing/storage'
          quote: 'Storing a parcel is free of charge for the first 48 hours.'
        - section: 'docs/faq.md#/faq/costs'
          quote: 'Recipients pay no charge for storing a parcel during the first two days.'
  - requirementMerged:
      ids: [req:hardware-1, req:operations-1]
      sources:
        - section: 'docs/hardware.md#/hardware/power'
          quote: 'When its battery falls below 15 percent, the locker station requests maintenance.'
        - section: 'docs/operations.md#/operations/alerts'
          quote: '| Battery below 15 % | The locker station requests maintenance |'
  - requirementMerged:
      ids: [req:app-1, req:privacy-1]
      sources:
        - section: 'docs/app.md#/app/account'
          quote: 'Deleting the account removes the recipient''s address and parcel history at once.'
        - section: 'docs/privacy.md#/privacy/deletion'
          quote: 'When a recipient closes their account, their address and their parcel history are erased immediately.'
  - requirementMerged:
      ids: [req:courier-1, req:lock-2]
      sources:
        - section: 'docs/couriers.md#/couriers/placing'
          quote: 'A courier cannot place a parcel into a reserved compartment.'
        - section: 'docs/lockers.md#/lockers/compartments'
          quote: 'Reserved compartments accept no parcel from a courier.'
  - requirementMerged:
      ids: [req:app-2, req:billing-2]
      sources:
        - section: 'docs/app.md#/app/payments'
          quote: 'On the first day of every month the recipient gets the invoice as a PDF file, so that it can be archived.'
        - section: 'docs/billing.md#/billing/invoices'
          quote: 'Invoices are sent to the recipient as a PDF on the first day of each month.'
  - diagnosticExists:
      rule: contradiction
      subjects: [req:courier-2, req:lock-3]
  - diagnosticExists:
      rule: contradiction
      subjects: [req:app-3, req:welcome-1]
  - diagnosticExists:
      rule: contradiction
      subjects: [req:operations-2, req:support-1]
  - diagnosticExists:
      rule: contradiction
      subjects: [req:courier-3, req:courier-app-1]
  - diagnosticExists:
      rule: contradiction
      subjects: [req:app-4, req:welcome-2]
  - diagnosticExists:
      rule: contradiction
      subjects: [req:operations-3, req:privacy-2]
  - requirementCount:
      min: 66
      max: 66
  - diagnosticCount:
      rule: contradiction
      max: 6
```
