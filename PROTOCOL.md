# Protocol values and their sources

- **Standard**: from the named public standard, or the public ELM327 datasheet.
- **Observed**: how existing diagnostic software talks to adapters and control units.
  Only values and rules were noted; no code was taken over.
- **Estimated**: our own choice, or from public descriptions.

## Adapter

| What | Value | Source |
| --- | --- | --- |
| Start commands | `ATZ`, `ATE0`, `ATL0`, `ATS1`, `ATH0`, `ATAL` | observed, adapted |
| More, when needed | `ATAT1`, `ATST32`, `ATCAF1`, `ATPB C0 01`; the adapter's stored parameters are never changed | observed |
| Time limit for a command | 2000 ms | observed |
| Time limit for `ATZ` | 3000 ms | estimated |
| Kinds of adapter | all treated as ELM327 | estimated |
| Speeds searched | 9600, 19200, 38400, 57600, 115200 baud | observed |
| More speeds searched | 230400 baud and faster | estimated |
| After `CAN ERROR` | wait 100 ms, ask once more | observed |
| After `NO DATA` | not asked again: a scan would take 2 s longer for every missing unit | estimated |
| Send address | `ATSH` and three hex digits | observed |
| Listening setup | `ATAT0`, `ATST0C`, `ATPB C0 01`, `ATSPB`; the short `ATST` lets acknowledges go out in time | observed, adapted |
| Listening | `ATMA`, stop with a return, read up to 300 ms, `>` must come | observed, adapted |
| Letting go of the bus | `ATPC` | observed |
| Bus speed | 500 kbit/s | observed |

## Long messages on newer cars (ISO 15765-2, UDS)

| What | Value | Source |
| --- | --- | --- |
| Flow control | `30 00 05`: no limit, 5 ms between frames (10 ms for OBD-II requests, where the adapter does it here) | observed |
| Filler byte | 55 hex | observed |
| Wait for the next frame | 1000 ms | observed |
| Wait after "still working" (7F xx 78) | 6000 ms | observed |
| Longest message | 4095 bytes | observed |
| Reply address, 7E0 to 7E7 | request + 8 | standard ISO 15765-4 |
| Reply address, other units | request + 6A hex | estimated |
| Long coding | data number 0600 hex | estimated |
| Login | service 27 03/04, key = seed + code | estimated |
| Repair shop code and date | data numbers F198 and F199 hex | standard ISO 14229 |

| Requests with 29 bits | 17FC00xx hex, reply 17FE00xx hex, xx = node | OBDb |
| OBD-II with 29 bits | 18DB33F1 hex, replies 18DAF1xx hex | standard ISO 15765-4 |
| Extended session for some values | service 10 03; ends by itself after 5 s | OBDb, standard ISO 14229 |
| Addresses of all-wheel drive (70F), tyre pressure (70B), high-voltage battery (7E5), electric drive (7E6), charger (744) | hex | OBDb |

## Older cars (VW TP 2.0, KWP2000)

| What | Value | Source |
| --- | --- | --- |
| Channel request | to 200 hex: `unit C0 00 10 00 03 01` (answer us on 300 hex) | observed |
| Time for the reply | 99 ms | observed |
| Valid reply | 7 bytes: `00 D0`, the answer address we asked for, then the unit's own | observed |
| Address the reply comes from | 200 hex + unit | estimated |
| Channel parameters | `A0 0F 8A FF 32 FF` | observed |
| Sent again | every 100 ms, for 1000 ms in all | observed |
| Block size | second byte of the unit's reply `A1` | observed |
| First byte of a frame | 2x = more follows, 0x = block full, 1x = last | observed |
| Wait for an acknowledge | 110 ms | observed |
| Tries for a frame | 3 | observed |
| Silence that ends a wait | 2500 ms | observed |
| Wait after "still working" | 5500 ms | observed |
| Longest "still working" in all | 30 s | estimated |
| Channel test when idle | `A3`, 948.6 ms after the last contact; reply `A1` | observed |
| Test repeated | after 1000 ms, 5 times | observed |
| End of a channel | `A8` | observed |

Rules for acknowledges (observed); `n` is a sequence number:

1. `Bn` with the expected number: go on.
2. `9n` with the expected number: the frames arrived; wait 100 ms, then go on.
3. `Bn` with another number: frames were lost; send again from frame `n`.
4. `9n` with another number: wait 650 ms and start the whole message again, counting from
   `n`. At most 5 starts.
5. After the last frame, the unit's answer counts as the acknowledge.
6. No acknowledge: send the last frame again.

Receiving (observed): a frame out of order is answered with `B` and the number expected.
The top bit of the length marks "still working" and is not part of the length.

## Fault numbers of older units

| Number | Meaning | Source |
| --- | --- | --- |
| 16384 to 17407 | P0000 + (number - 16384) | estimated from public descriptions |
| 17408 to 18431 | P1000 + (number - 17408) | estimated from public descriptions |
| 18432 to 19455 | P2000 + (number - 18432) | estimated from public descriptions |
| 19456 to 20479 | P3000 + (number - 19456) | estimated from public descriptions |
| C000 hex and above | U codes | standard SAE J2012 |

Status byte: low four bits are the kind of fault, bits 5 and 6 the storage state, bit 7
the warning lamp (standard ISO 14230-3).

## Measuring groups

Each field has a formula number and two
bytes `a` and `b`. About 65 formulas are built in, from public descriptions (estimated);
unknown ones are shown as plain bytes. The most common:

| Formula | Calculation | Unit |
| --- | --- | --- |
| 1 | a × b ÷ 5 | rpm |
| 2 | a × b × 0.002 | % |
| 5 | a × (b - 100) × 0.1 | °C |
| 6 | a × b × 0.001 | V |
| 7 | a × b × 0.01 | km/h |
| 15 | a × b × 0.01 | ms |
| 18 | a × b × 0.04 | mbar |
| 25 | b × 1.421 + a ÷ 182 | g/s |

## Values by number (newer units)

Names of F180 to F19E follow ISO 14229-1. F400 to F4FF hold the standard engine values of
SAE J1979 (the last two digits are the value's number) and use the same formulas as the Live
page. Every other number is specific to the part. Its meaning comes from the person's own notes or
files, or from OBDb (`assets/obdb/signals.tsv`), which was built by drivers trying numbers on
their cars. How well a number fits the car is judged in `src/signals.rs`:

1. answered by the same generation (from the type code in the VIN and the model year),
2. answered by sister models on the same platform,
3. listed for the model without an answer on record,
4. known only from other cars. These are tried only when asked for.

Which type codes and years belong to a generation is estimated from public descriptions.

## Checks

Engine values and exhaust self-tests follow SAE J1979. The battery limits are common
workshop figures (estimated): at rest from 12.4 V, while starting from 9.6 V, engine running
13.2 to 15.0 V.

## Known limits

- Never tried on a real car or with a real adapter. Timing with cheap clones is the biggest risk.
- Most texts for car-specific values, coding and faults are missing: there is no free source.
