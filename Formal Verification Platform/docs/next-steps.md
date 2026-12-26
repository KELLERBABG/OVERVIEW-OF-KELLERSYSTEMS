# Nächste Phase: die offenen Fälle nach Ursache

> **Ergebnis des K1-Batches (Nachtrag, siehe §7).** chrono **421 / 515 (81,7 %)** —
> 368 proved, 53 FAIL, 94 offen; serde **193 / 228** unverändert. Die Zielmarke aus
> §6 (**428 / 200**) ist damit **verfehlt**, nicht nachträglich gesenkt. Der Hebel
> bleibt trotzdem im Code: gemessen +8 entschiedene Obligationen, alle bewiesen,
> **kein** neuer FAIL und kein verlorener Beweis. §5/§6 bleiben als Planungsstand
> stehen, §7 hält fest, was davon eingelöst wurde und was nicht.

Stand: eingefroren nach dem Batch „Definitionen nur für erreichbare Symbole"
(`assert_definitions_reached`). Alle Zahlen unten sind aus den Report-Artefakten
nachgerechnet, nicht aus dem Gedächtnis.

## 0. Messgrundlage

| Korpus | Artefakt | entschieden | proved | FAIL | offen | Quote |
|---|---|---|---|---|---|---|
| chrono | `chrono/report.json` eines Wiederholungslaufs dieses Batches (Verzeichnis danach entfernt) | 413 / 515 | 360 | 53 | 102 | 80,2 % |
| serde | `tmp_audit/rust2_serde.json` (deckt sich exakt mit dem eingefrorenen Stand) | 193 / 228 | 187 | 6 | 35 | 84,6 % |

Der chrono-Lauf wurde für diese Notiz einmal wiederholt, um die Per-Obligation-Begründungen
zu haben; er reproduzierte 413 / 360 / 53 / 102 exakt. Das temporäre Verzeichnis ist danach
entfernt worden, die Notiz ist das einzige neue Artefakt. Die Zuordnung ist mit einem Skript
über die `details`-Texte gerechnet; die Zeilen unten nennen die Regel pro Topf, damit sie
nachvollziehbar bleibt.

Zwei Zahlen, die man beim Lesen der Reports leicht verwechselt:

- `findings` enthält **192 WARN** für chrono, davon **90 unmodellierte Panic-Sites**
  (`coverage.panic_sites = 90`, davon 1 entschieden). Die offenen *Obligationen* sind
  `192 − 90 = 102` = `coverage.undecided`. Panic-Sites zählen nicht in die 102 und
  tauchen in dieser Notiz nicht als Topf auf (eigene Baustelle: Aufrufe wie
  `Option::unwrap` in Bodies, die nicht gelesen werden).
- Ein `details`-Text kann **zwei** Begründungen enthalten (`… ; the result of the call
  to `X` is not modelled`). Die Töpfe unten zählen jeweils die **erste** Begründung,
  damit die Summen aufgehen; die Kopplung wird pro Topf benannt.

## 1. chrono: 102 offene Obligationen nach Ursache

| # | Topf | Zahl | Belegstelle im Encoder | Beispiel-Blöcke |
|---|---|---|---|---|
| O1 | Länge hinter einem fetten Zeiger nicht als ein Objekt benennbar (`PtrMetadata`) | **25** | `src/path_state.rs:2340–2354` (`Rvalue::UnaryOp(UnOp::PtrMetadata)` → `metadata_value`) | `format::formatting::DelayedFormat::format_fixed` bb43/46/50/54/58, `format::strftime::StrptimeItems::parse_next_item` bb×4, `format::scan::short_month0` bb×3, `short_weekday` bb×3 |
| O2 | Lesen durch einen Zeiger, den der Encoder nicht modelliert (`(*_1)[_2]`) | **29** | `src/path_state.rs:2208` (Rvalue-Schreibpfad → `forget` mit „is read from …") | `format::parse::parse_rfc3339` **15**, `format::scan::comment_2822` 3, `format::parsed::Parsed::to_naive_time` 2, `naive::date::yo_to_cycle` 2 |
| O3 | Ergebnis eines nicht modellierten Aufrufs | **25** | `src/path_state.rs:2790–2812` (Callee-Rückgabe unmodelliert) | 17 × `?`/`Try::branch` (14 × `<Result<u8, ParseError> as Try>::branch`), 8 × kleine Accessoren (`Datelike::year` 7, `NaiveDate::month`/`month0` 6, `Timelike::hour` 3, `From<u8>` 5, `Duration::as_secs`/`subsec_nanos` 3, `num_nanoseconds`, `trailing_zeros`, `leading_zeros`, `Enumerate::next`) |
| O4 | Solver antwortet `unknown` — **ohne** Begründung im Report („Complex state") | **23** | `src/verifier.rs:1408–1415` (`SatResult::Unknown` → `WARN (unknown)`, kein `undecided`-Eintrag) | `datetime::DateTime::timestamp` 3, `timestamp_micros`/`timestamp_millis`/`timestamp_nanos_opt` 6, `naive::date::NaiveDate::num_days_from_ce` 2, `signed_duration_since` 2, `to_epoch_days`, `add_days`, `IsoWeek::week0`, `Parsed::to_naive_datetime_with_offset` 2 |

**Summe: 25 + 29 + 25 + 23 = 102.** ✔

Kopplungen, die für die Aufwandsschätzung wichtig sind (aus den `details`-Texten gezählt):

- **Alle 18 Vorkommen von `Try::branch` liegen in O2-Objekten** (18 der 29 O2-Einträge
  nennen `branch` als *zweite* Begründung). Der `?` ist dort nicht das Problem: `digit`
  liest `bytes[index]` (`chrono/src/format/parse.rs:261–266`, `bytes: &[u8; 19]`), der
  Wert hinter dem Index ist unbekannt, also ist die Variante von `Result` unbekannt,
  also bricht `model_try_branch` an `discriminant.is_none() && symbolic.is_none()` ab
  (`src/path_state.rs:4167`). **O3 ist damit zu ~2/3 Folge von O2, nicht eigenständig.**
- 23 der 29 O2-Einträge und 3 der 25 O1-Einträge tragen eine zweite Begründung; die
  zweite ist fast immer ein Accessor (`month0`, `year`, `hour`) oder `branch`. Wer O1/O2
  löst, hebt also erst die erste Schicht.
- O1 und O2 haben dieselbe Wurzel („das Objekt hinter einer Referenz benennen"), treten
  aber an verschiedenen Rvalues auf: O2 beim *Lesen* durch die Referenz, O1 beim Lesen
  der *Länge* (`PtrMetadata`). `format_fixed` erscheint in beiden.

## 2. chrono: 53 FAILs nach Ursache

Alle 53 haben einen Zeugen im Report. Die Töpfe unten sind nach der **fehlenden
Voraussetzung** geschnitten, die den Zeugen ausschließen würde — nicht nach Datei.
„Invariante" heißt: ein Wert, den der Typ `chrono` per Konstruktion nicht annehmen kann.

| # | Topf | Zahl | fehlende Voraussetzung | Belege (Zeuge) |
|---|---|---|---|---|
| F1 | `TimeDelta`-Wertebereich | **18** | `secs.abs() <= i64::MAX / 1000` (chrono: `MAX_SECS`) | `checked_add` bb0/1/4 (`secs = i64::MAX`), `checked_sub` bb0/1/4, `checked_div` bb3/10/14/16 (`secs = i64::MIN, rhs = -1`), `neg`/`Neg::neg`, `abs`, `num_milliseconds` bb1/5, `Display::fmt` bb28 (`src/time_delta.rs:327/381/395/423/443/504/524/601`) |
| F2 | `FixedOffset`-Wertebereich | **4** | `-86400 < local_minus_utc < 86400` | `FixedOffset::utc_minus_local` bb0 (`_2 = -2147483648`), `FixedOffset as Debug>::fmt` bb1 (`offset = -2147483648`), `OffsetFormat::format` bb10 (`off = -2147483648`) und bb15 (`off = 2147483618`) |
| F3 | `NaiveTime`-Invarianten | **7** | `0 ≤ frac < 2e9`, `secs < 86400` | `overflowing_add_signed` bb16/bb26 (`frac = ±2147483648`), `overflowing_add_offset` bb1, `overflowing_sub_offset` bb1, `with_minute` bb5/bb7, `with_second` bb4 |
| F4 | `NaiveDate`-Bitfelder | **13** | `Mdf`/`YearFlags` gepackt: `year_mod_400 < 400`, `ordinal < 366`, gültige `ymdf` | `Mdf::ordinal` bb1 (`_7 = 131071`), `ordinal_and_flags` bb1, `YearFlags::from_year_mod_400` bb0 (`_3 = 400`), `cycle_to_yo` bb2/bb4 (`_9 = 401`), `yo_to_cycle` bb0/bb1, `YearFlags::nisoweeks` bb0, `IsoWeek::from_yof` bb1/bb4/bb11 (`year = i32::MIN/MAX`), `day0` bb2, `num_days_from_ce` bb14 |
| F5 | Format-/Scan-Länge und -Wertvoraussetzungen | **11** | `index < len`, `consumed ≤ 9`, `v < 100`, `nano < 2e9`, `n ≥ 0`-Abbruch beim Iterator | `parse::digit` bb0 (`index = 31` gegen `19`), `scan::nanosecond` bb9/bb10, `nanosecond_fixed` bb4, `format_numeric::write_one` bb0 (`48 + 224`), `Parsed::to_naive_time` bb34 (`nano = 1000000000`), `parse_rfc2822` bb45, `strftime::…::error` bb4, `timezone_offset_2822::{closure#1}` bb0, `NaiveDateWeeksIterator::nth_back` bb4 (`(n as u64 + 1) * 7` ohne `n < len`), `weekday_set::from_array` bb2 (`C = 0`) |

**Summe: 18 + 4 + 7 + 13 + 11 = 53.** ✔

Einordnung:

- F1–F4 (42 von 53) sind Zeugen, die gegen eine **Typ-Invariante verstoßen, die chrono selbst zusichert**
  (`MAX_SECS`, `FixedOffset`-Bereich, `NaiveTime`-`frac`/`secs`, gepackte `ymdf`).
  Sie sind in einem *korrekten* chrono-Aufruf nicht erreichbar — aber das ist eine Aussage
  über chrono, nicht über den Verifier: er kennt die Invariante nicht, weil sie nirgends in
  der Analyse steht. **Ob ein Zeuge wirklich unerreichbar ist, entscheidet pro Fall erst ein
  Replay / eine gezielte Annahme** (offene Frage 3).
- F5 (11 von 53) sind Voraussetzungen über *Lokale* (`index`, `consumed`, `n`, `v`), die im
  Programm an anderer Stelle geprüft werden (Schleifen-Guard, `len()`-Vergleich). Sie sind
  der FAIL-Anteil derselben Wurzel wie O1/O2: fehlt die Länge, fehlt der Guard.
- Der jüngste Zugewinn (2 FAILs in `overflowing_add_signed`) steckt in F3 und ist genau die
  Klasse, die der vorige Batch durch die Definitions-Kürzung *entschieden* hat.

## 3. serde: 35 offene Obligationen nach Ursache

| # | Topf | Zahl | Belegstelle | Beispiele |
|---|---|---|---|---|
| S1 | Ergebnis eines nicht modellierten Aufrufs | **13** | `src/path_state.rs:2790–2812` | `<vec::IntoIter<…> as Iterator>::count` 2, `<slice::Iter<…> as Iterator>::count` 2, `<Fuse<I> as Iterator>::count` 2, `Option::<usize>::unwrap` 3, `format_u8` 3, `std::mem::size_of::<Element>` 1 |
| S2 | Zeiger in die eigene Storage des Bodys | **6** | `src/path_state.rs:1884` | `SeqDeserializer/MapDeserializer::next_pair`/`next_element_seed` (6×, `_3`/`_4` = Zeiger auf lokale Iterator-Storage) |
| S3 | Länge hinter einem fetten Zeiger nicht benennbar | **10** | `src/path_state.rs:2340–2354` | `serde_core::ser::impls::format_u8` bb5/6/7/9/10/14/15/17/18/21 (`out: &mut [u8]`, aufgerufen mit `&mut [0u8; 3]`) |
| S4 | Zuweisung aus einem nicht modellierten Statement | **4** | `src/path_state.rs:2440–2475` | `internals::check::check_identifier` bb34/bb37 (`variants (_5)` aus dem Match auf `Data::Enum`, je 2× in `serde_derive` und `serde_derive_internals`) |
| S5 | Lesen durch einen unmodellierten Zeiger | **2** | `src/path_state.rs:2208` | `Duration`/`SystemTime::deserialize::check_overflow` bb0 (`(*_7)` mit Ursprung `{alloc98: &u32}` / `{alloc104: &u32}`) |

**Summe: 13 + 6 + 10 + 4 + 2 = 35.** ✔ (nach Assertion-Art: 22 × overflow, 10 × bounds, 3 × divzero)

Nur 2 der 35 tragen eine zweite Begründung — serde ist damit der *sauberere* Prüfstand
für Encoder-Änderungen: fast jeder Fall misst genau einen Hebel.

## 4. Offene Fragen (nur durch einen Lauf zu entscheiden)

1. **O4: `unknown` oder Timeout?** Die 23 O4-Fälle tragen keine Begründung. Ob Z3 am
   Zeitlimit (5000 ms) scheitert oder die Formel echt unentscheidbar ist, sagt der Report
   nicht. Ein Lauf mit `--solver-timeout 20000` würde es klären, kostet aber einen
   vollständigen chrono-Lauf; ein billiger Ersatz existiert nicht, weil sich Blöcke nicht
   einzeln anfordern lassen.
2. **O3-Accessoren: entschieden oder bewiesen?** Ein Modell für `Datelike::year` liefert
   einen *frischen beschränkten* Wert; die Obligation wird damit entschieden, aber ob sie
   PASS oder FAIL wird, hängt an der Arithmetik. Ein Modell ohne die zugehörige Invariante
   (F4) kann WARN in FAIL verwandeln — das ist schlechter als der Status quo.
3. **Erreichbarkeit der 53 Zeugen.** Der Report pinnt jeden Zeugen, aber ob ein Aufrufer ihn
   erzeugen kann, entscheidet erst ein Replay oder das Modellieren der Invariante. Bis dahin
   ist „unerreichbar" eine *begründete Vermutung*, keine Messung.
4. **`digit`-Kette.** Dass die 15 `parse_rfc3339`-O2-Fälle über `digit` → `bytes[index]` →
   `branch` zusammenhängen, ist aus dem Quellcode und der Report-Struktur abgeleitet
   (`parse.rs:261–266`, `path_state.rs:4167`), aber nicht durch einen isolierten Lauf
   bestätigt. Ein Fixture-Fall „`&[u8; N]` + Index + `?`" würde es in Sekunden zeigen; er
   wurde bewusst *nicht* angelegt, weil `tests/` in diesem Batch unverändert bleiben sollte.

## 5. Kandidaten für die nächste Phase

Upside ist immer „entschieden", nicht „bewiesen" — die Zahl nennt die Fälle, die der Hebel
aus dem offenen Topf holt, mit Herleitung aus den Tabellen oben.

### K1 — Länge hinter einer Coercion benennen (O1 + S3)

- **Hebel:** `metadata_value` bekommt den Weg von der Unsize-Coercion (`&mut [u8; 3]` →
  `&mut [u8]`) zum Array-Local zurück, statt an „nicht als ein Objekt benennbar" zu enden.
- **Upside:** chrono **22** (O1, die 22 Einträge ohne zweite Begründung) + serde **10** (S3)
  = **32** entschiedene Obligationen; realistisch 60–70 % davon als *bewiesen*, weil die
  Bounds-Obligationen mit bekannter Länge glatt durchgehen (z. B. `out[0..3]` gegen `len = 3`).
- **Code:** `src/path_state.rs` (`metadata_value`, `Rvalue::UnaryOp(UnOp::PtrMetadata)`,
  ggf. `Rvalue::Cast`/`Unsize`-Pfad), kein Verifier-Eingriff.
- **Risiko:** niedrig. Es wird eine Länge *benannt*, die das Programm schon hat; kein Beweis
  kann dadurch verloren gehen (mehr Constraints können nur FAIL → PASS drehen). Prüfen:
  `potency_probe` (13/13), `local_return` (21/21, Golden), Suite, dann ein serde- und ein
  chrono-Lauf.
- **Beweisstärke:** unverändert stark — nur die Query wird präziser.

### K2 — Iterator-Modelle für `vec::IntoIter`/`slice::Iter`/`Fuse`/`Enumerate` (S1, S2, O3-Rest)

- **Hebel:** `count`/`next` als Kursor-Modell (Cursor + Länge), wie es für `Fused`/`Map`
  schon existiert (`IteratorKind`, `model_count`, `model_fuse`).
- **Upside:** serde **12** (6 × `count`, 6 × `next`) + chrono **1** (`Enumerate::next`) = 13;
  realistisch 8–10 bewiesen, weil der Zähler danach eine beschränkte Größe ist
  (`deserialize_seq` prüft `len`-Arithmetik).
- **Code:** `src/path_state.rs` (`apply_known_callee`, `IteratorKind`, `model_count`).
- **Risiko:** niedrig–mittel. Ein Kursor-Modell muss die Elementgröße/`len`-Invariante treffen,
  sonst entstehen Zeugen, die das Programm nicht hat; Fixture-Fälle (ein `count`-Fall, ein
  `next`-Fall) sichern es.
- **Beweisstärke:** unverändert (Modell statt Vergessen), aber *prüfbar* nur über neue
  Fixture-Assertions.

### K3 — Kleine Accessoren (`Datelike::year`/`month`, `Timelike::hour`, `Duration::as_secs`)

- **Hebel:** acht kleine Modelle in `apply_known_callee` (O3-Rest).
- **Upside:** chrono **8** — aber: die Werte hängen an den gepackten `ymdf`-Feldern (F4), ein
  Modell liefert nur ein beschränktes Symbol. Erwartung: 8 entschieden, davon **wenige
  bewiesen**, einige als neue FAILs. Zusammen mit K1 hebt es die 25 O1/O2-Fälle, die einen
  Accessor als zweite Begründung tragen — dieser Gewinn ist aber erst nach K1 sichtbar.
- **Risiko:** mittel. Neue FAILs mit unplausiblen Zeugen sind ein Rückschritt im Signal.
  Nur sinnvoll *zusammen* mit der Invariante aus K4.
- **Beweisstärke:** unverändert, aber die Aussage wird schwächer (frische Symbole).

### K4 — Typ-Invarianten aus den Konstruktoren ableiten (F1–F4)

- **Hebel:** für `TimeDelta`/`FixedOffset`/`NaiveTime`/`NaiveDate` die Invariante als
  Vorbedingung in den Zustand schreiben — nicht geraten, sondern aus den `assert!`/`checked_*`
  der Konstruktoren der Crate selbst abgeleitet (die Analyse sieht diese Bodies).
- **Upside:** **42** FAILs (F1 18 + F2 4 + F3 7 + F4 13) können zu PASS werden — das ist der
  einzige Hebel, der die chrono-Quote in die Nähe von 90 % bringt (413 + ~40 → ~88 %).
- **Code:** `src/path_state.rs` (Invarianten-Registry + Anwendung an `Deref`-Lesevorgängen),
  `src/verifier.rs` (Verdrahtung).
- **Risiko:** **hoch und asymmetrisch.** Eine falsch geratene Invariante erzeugt einen
  falschen PASS — genau das, was „99 % Prüfsicherheit" zerstört. Zusätzlich: die Invariante
  gilt nur für Werte, die durch die Konstruktoren gegangen sind; für `unsafe`-Pfade nicht.
  Prüfen nur mit Gegenprobe: Fixture-Fall, der die Invariante *verletzt* und FAIL bleiben
  muss.
- **Beweisstärke:** **wird stärker** (neue Vorbedingung) — deshalb ist das Risiko echt und
  nicht bloß Sorgfalt.

### K5 — Nichts tun

- Die Zahlen sind 80,2 % / 84,6 % bei 219 Suite-PASS und 133/135 im Progress-Metrik. Der
  verbleibende Rest ist zu 42/53 (chrono-FAILs) eine Aussage über fehlende Invarianten, nicht
  über fehlende Analyse. Wer keine Invarianten einführen will, hat hier einen legitimen
  Endpunkt; O4 (23 `unknown`) bliebe dann für immer offen.

## 6. Empfehlung für den nächsten Batch

**K1 (Länge hinter einer Coercion), dazu K2 als Zugabe.** Beides formt nur die Query, beide
sind an denselben Prüfstand gebunden (serde ist der saubere Prüfstein, chrono der große
Gewinn), und keiner kann einen bestehenden Beweis kosten.

**Zielmarke (eine, messbar):**

> **chrono ≥ 428 / 515 (83,1 %) und serde ≥ 200 / 228 (87,7 %)**, bei unverändert
> 219 Suite-PASS, 230 Unit-Tests, `local_return` 21/21 mit identischem Golden und ohne
> per-Case-Regress in `progress-metric.py`.

Herleitung der Marke: O1 22 + S3 10 = 32 entschiedene Kandidaten; bei 70 % Trefferquote sind
das 22 Fälle, konservativ auf 15 chrono und 7 serde gerundet (413 + 15 = 428, 193 + 7 = 200).
K2 (Iteratoren, 12 serde-Fälle) ist in der Marke **nicht** enthalten: es kommt nur dazu,
wenn K1 sitzt, und würde serde auf bis zu 212 / 228 (93,0 %) heben. Fällt K1 unter 60 %
Trefferquote, ist die Marke verfehlt — dann wird sie nicht nachträglich gesenkt, sondern der
Hebel wird verworfen und K4 (Invarianten) neu bewertet.

**Billige Prüfstrategie (in dieser Reihenfolge, jede Stufe bricht früh ab):**

1. `cargo test --bin keller-verify` (2 s) — neue Unit-Tests für `metadata_value` mit
   Array-Local und Coercion.
2. `tests/potency_probe` (Sekunden) — die drei Loop-Obligations, die der vorige Batch
   bereits einmal gekostet hat.
3. `tests/local_return` (Sekunden) + Golden-Diff — die sechs Beweise des letzten Batches.
4. `tests\run_tests.cmd` (8 min, nie parallel) — die 219 PASS.
5. erst dann serde (~5 min) und chrono (~7 min) als Messläufe, plus `progress-metric.py`.

Wenn Stufe 2 oder 3 rot wird, ist der Hebel falsch verdrahtet — dann nicht weiter messen,
sondern zurückbauen. Das ist die Lehre aus dem `def_defined`-Fehler dieses Batches: die
Suite hat ihn gefunden, nicht der chrono-Lauf.

## 7. Ergebnis des K1-Batches (gemessen)

Gebaut wurde K1 in drei Teilen, alle in `src/path_state.rs`:

1. **`str::as_bytes`/`as_bytes_mut` als Länge des Empfängers** (`model_as_bytes`):
   die zurückgegebene `&[u8]` hat so viele Bytes wie der Empfänger, also ist ihre
   Länge die des Empfängers. `metadata_value` liest die aufgezeichnete Tatsache
   für einen Ort, den der Body schreibt, zurück, statt ihn unbenennbar zu lassen.
2. **`Unsize`-Coercion als Konstante** (`BodyWrites::unsize_lengths`): `&mut [u8; 3]`
   → `&mut [u8]` ist eine Slice mit genau drei Elementen; die Zahl kommt aus dem
   Typ des Operanden, nicht aus einer Annahme. Der Fake-Borrow, über den MIR die
   Metadaten liest (`_6 = &raw const (*_3)`, dann `PtrMetadata(_6)`), erbt sie.
3. **Eingrenzung**: der Empfänger von `as_bytes` muss ein Objekt sein, das der Body
   als *eines* benennen kann (`metadata_value`, nicht `slice_length`). Grund steht
   unten — mit der weiteren Fassung entstanden zwei falsche FAILs.

### Messung

| Korpus | entschieden | proved | FAIL | offen | Quote | vorher |
|---|---|---|---|---|---|---|
| chrono | **421 / 515** | 368 | 53 | **94** | 81,7 % | 413 / 360 / 53 / 102 |
| serde | 193 / 228 | 187 | 6 | 35 | 84,6 % | unverändert |

Die 8 neu entschiedenen Fälle sind alle **bewiesen** und liegen in drei Funktionen:
`format::scan::short_month0` (3 Bounds-Checks), `format::scan::short_weekday` (3) und
`format::scan::timezone_offset::digits` (2) — genau die Form „`let b = s.as_bytes()`,
Wächter über `s.len()`/`b.len()`, dann `b[i]`". Die FAIL-Menge ist **unverändert 53**
(nachgezählt über die Töpfe aus §2: 18 + 4 + 7 + 13 + 11), es kam also kein FAIL
hinzu und keiner ging verloren.

### Die zwei FAILs, die die erste Fassung erzeugte

Mit `slice_length` (der Pseudo-Fallback) statt `metadata_value` als Quelle der
Empfänger-Länge wurden zwei Bounds-Checks in `format::parse::parse_internal`
(bb140/bb142, `s.as_bytes()[0]`/`[1]`) zu FAILs mit Zeugen `len = 0`. Ursache steht
im Obligation-Text: der Wächter spricht über `mir_169_len`, der Check über
`mir_175_len` — beide sind Kopien des *schleifengeführten* `s`, das pro Trip neu
geslict wird. Jede Kopie bekäme ihre eigene Pseudo-Länge, der Wächter bände also
nichts. Ist der Empfänger nicht als ein Objekt benennbar, bleibt der Aufruf jetzt
unmodelliert — die zwei Fälle sind wieder offen, nicht FAIL.

### Was von O1 offen bleibt (17 statt 25)

| Funktion | Zahl | fehlt |
|---|---|---|
| `DelayedFormat::format_fixed` | 8 | `&'static [&'static str]` aus einer `const fn` (`am_pm`, `short_months`, `decimal_point`) hat keine Länge — die Rückgabe ist kein Skalar und kein Aggregat, `apply_local_return_value` lehnt sie ab |
| `StrftimeItems::parse_next_item` | 4 | dasselbe über `&remainder[..nextspec]`, zusätzlich ist `nextspec` aus `find(..).unwrap_or(len)` unbekannt |
| `write_rfc2822` | 2 | wie `format_fixed` |
| `parse_internal` | 2 | der schleifengeführte Empfänger aus dem Abschnitt darüber |
| `timezone_offset_2822` | 1 | `name (_9)` aus einer nicht gelesenen Funktion |

Der nächste Hebel für diese Gruppe ist **nicht** mehr K1, sondern eine Länge für
`&'static [T]` (die Allokation hinter einem Static hat eine bekannte Elementzahl)
— das ist ein eigener Batch mit eigener Gegenprobe, weil eine falsch geratene
Static-Länge genau die Sorte falscher PASS erzeugt, die §5/K4 beschreibt.

### Prüfkette dieses Batches

1. `cargo test --bin keller-verify` — 230 Tests, 0 Fehler.
2. `tests/potency_probe` — 13 / 13 bewiesen, kein WARN, kein FAIL (exit 0).
3. `tests/local_return` — 17 proved / 4 FAIL wie zuvor, Golden byte-identisch.
4. neue Fixture `tests/slice_length` — 10 Obligationen: 8 proved (die bewachten
   Zugriffe plus die In-Bounds-Schreibungen der Coercion), 2 FAIL an den ungeprüften
   Zugriffen, einer davon mit Zeuge `len = 3`. Golden byte-identisch.
5. `tests\run_tests.cmd` — **221 PASS, 0 FAIL** (219 + 2 für den neuen Fall).
6. `scripts/progress-metric.py` — kein Per-Case-Regress, Korpus um einen Fall
   gewachsen (143 / 145 entschieden).

Die neue Fixture ist die Gegenprobe, die §5 für K1 verlangte: sie enthält beide
Richtungen. Ein Modell, das die Länge zu groß rät, würde `array_unguarded[5]`
beweisen — der Fall muss FAIL bleiben, und er tut es.

### Urteil

Die Zielmarke aus §6 ist verfehlt (421 < 428, serde 193 < 200), und zwar an einer
Stelle, die die Schätzung nicht sah: die 10 serde-Kandidaten (S3, `format_u8` mit
`out: &mut [u8]`) hängen an einer **Parameter**-Länge, die erst der Aufrufer kennt
(`&mut buf` mit `[u8; 3]`). Eine Body-lokale Regel kann sie nicht liefern; das wäre
ein Vorbedingungs-Mechanismus über Aufrufgrenzen, also ein eigener Batch. Der Hebel
bleibt trotzdem drin, weil er gemessen streng positiv ist (+8 bewiesen, 0 neue FAIL,
0 verlorene Beweise) — verworfen wird die *Marke*, nicht der Gewinn. K2 (Iteratoren)
wurde nicht begonnen: es war in §6 ausdrücklich als Zugabe nur für den Fall
vorgesehen, dass K1 sitzt.

## §7.1 Der Mechanismus über die Aufrufgrenze (K1b)

Der in §7 benannte Blocker war: eine **Slice-Parameter**-Länge, die der Body nicht
kennen kann, weil erst der Aufrufer die Slice festlegt. Gebaut ist dafür ein
Vorbedingungs-Mechanismus über die Aufrufgrenze — und zwar als Klasse, nicht als
Sonderfall.

### Was gebaut wurde

1. **`summary::build_parameter_lengths`** (`src/summary.rs`): ein Scan aller Bodies
   des Crates nach *direkten* Aufrufen privater Funktionen mit Slice-Parametern, die
   im Body eine Länge lesen (`PtrMetadata`). Ein Parameter bekommt eine Summary nur
   unter vier Bedingungen:
   - die Funktion ist **privat** (`Visibility::Restricted`) und ihr Item wird
     nirgends als Wert genommen (kein indirekter Aufruf möglich);
   - **jede** Aufrufstelle übergibt eine Länge, die der Scan aus dem *Operandentyp*
     liest (`&mut buf` auf `[u8; 4]` hinter der `Unsize`-Coercion), nicht aus einer
     Annahme über den Aufrufer;
   - **alle** Aufrufstellen sind sich über *dieselbe* Zahl einig;
   - mindestens eine Aufrufstelle existiert.
   Stimmt eine Stelle nicht zu oder ist ihre Länge unlesbar, wird die Summary
   verworfen — nicht gemittelt, nicht auf das Minimum gesetzt.
2. **`PathState::assume_parameter_length`** (`src/path_state.rs`): legt die Zahl auf
   den Symbol, den der Body ohnehin liest (`len_<param>`), und gibt
   `len_<param> == N` als Annahme zurück. `PathState::assumed_lengths` ist die
   *Menge* dieser Parameter; sie entscheidet nur, ob ein `PtrMetadata` über
   `&raw const (*_p)` mit `p`s Länge antworten darf (`BodyWrites::bare_borrows` +
   Gate in `metadata_value`). Für jeden anderen Body bleibt der alte Pfad.
3. **`verifier.rs`**: baut die Map einmal pro Lauf, hängt die Annahme an den
   `entry_guard`, startet den Walk mit `PathState::with_assumed_lengths` und
   schreibt sie sichtbar auf die Konsole:
   `[PASS] Parameter length in stamp: out = 4 is fixed by all 2 call site(s), so this body is checked under it`.

### Warum das die Klasse trifft und nicht den Fall

Die vier Bedingungen oben sind Eigenschaften der *Aufrufstellen*, nicht der
Funktion: jede private Funktion mit Slice-Parametern wird gleich behandelt. Die
Fixture `tests/param_length` pinnt beide Richtungen und die Verweigerung:

| Form | Ergebnis |
|---|---|
| `stamp` zweimal mit `&mut [u8; 4]`, `out[0]`/`out[1]` | **proved** unter 4 |
| `stamp_bad` zweimal mit `&mut [u8; 4]`, `out[4]` | **FAIL**, Zeuge `out (_1).len = 4` |
| `stamp_refused`, einmal mit `[u8; 4]`, einmal mit `[u8; 8]` | **undecided** — keine Annahme |

Die dritte Zeile ist die Gegenprobe: die Aufrufstellen widersprechen sich, also wird
nichts angenommen, statt sich für eine der beiden Zahlen zu entscheiden. Ein Modell,
das hier die erste Zahl nähme, bewiese einen Zugriff, den die Hälfte der Aufrufer
panisch macht.

### Messung

| Korpus | entschieden | proved | FAIL | offen | Quote | vorher |
|---|---|---|---|---|---|---|
| chrono | 422 / 515 | 369 | **53** | 93 | 82,0 % | 421 / 368 / 53 / 94 |
| serde | 193 / 228 | 187 | **6** | 35 | 84,6 % | unverändert |

Die FAIL-Töpfe sind unverändert (53 / 6). In **keinem** der beiden Korpora feuert
der Mechanismus: chronos und serdes Log enthalten keine Zeile
`[PASS] Parameter length`. Die eine Zahl, die sich in chrono bewegt hat
(421 → 422 entschieden, 94 → 93 offen, proved 368 → 369), stammt damit **nicht** aus
diesem Batch, sondern aus der Solver-Streuung an der 5-s-Grenze; sie ist als
+1 bewiesen verbucht, aber nicht diesem Hebel zuzuschreiben.

### Warum keiner der 27 entschieden wird — pro Gruppe eine andere Ursache

| Gruppe | Zahl | warum die Annahme nicht greift (neu benannt) |
|---|---|---|
| serde `format_u8` | 10 | **`sites-disagree`**: die drei Aufrufstellen übergeben `[u8; 3]`, `[u8; 15]` und `&mut buf[written + 1..]`. Die dritte Länge ist `15 - (written + 1)`, also nur in der Schleife des Aufrufers bekannt. Keine Zahl, auf die sich alle Stellen einigen; „15" wäre für die dritte Stelle falsch, „3" für die zweite |
| chrono `format_fixed` (8), `write_rfc2822` (2) | 10 | **`length-of-call-result`**: die Länge kommt aus einer `&'static [&'static str]`, die eine `const fn` zurückgibt (`am_pm`, `short_months`, `decimal_point`) — kein Slice-Parameter, also greift die Vorbedingung nicht. Und selbst mit ihrer Länge bliebe der *Index* unbekannt (`month0()`, `num_days_from_sunday()`); die Benennung würde aus einem WARN einen FAIL machen |
| chrono `parse_next_item` | 4 | **`index-from-find`**: die Länge wäre da (`&remainder[..nextspec]`), aber `nextspec` stammt aus `find(..).unwrap_or(len)`; der Index ist die Unbekannte, nicht die Länge |
| chrono `parse_internal` | 2 | **`loop-carried-copy`**: Wächter über `mir_169_len`, Check über `mir_175_len` — Kopien des schleifengeführten `s` (steht schon in §7) |
| chrono `timezone_offset_2822` | 1 | **`receiver-from-unread-body`**: `name (_9)` kommt aus einer Funktion, deren Body nicht gelesen wird |

Die drei Ursachen `sites-disagree`, `length-of-call-result` und `index-from-find`
sind neu benannt und von der alten Ursache („der Body kann die Länge nicht
benennen") verschieden. Für 17 der 27 Fälle ist die Länge **nicht** das fehlende
Stück, sondern der Index/Wert; für die 10 serde-Fälle fehlt die Einigkeit der
Aufrufer, nicht der Mechanismus.

### Urteil

Die Marke aus §6 bleibt verfehlt: **chrono 422 < 428**, **serde 193 < 200**. Der
Mechanismus ist gebaut, gemessen und gepinnt, entscheidet in den beiden Korpora
aber keinen der 27 Fälle, weil keiner von ihnen die Vorbedingung erfüllt. Die
Alternative — die Zahl zu raten (Minimum oder erste Stelle) — würde falsche PASS
erzeugen und ist genau das, was §5/K4 verbietet. K2 wurde nicht begonnen: §6 sieht
es nur vor, wenn K1 sitzt.

Der nächste Hebel für die 17 chrono-Fälle ist **kein** Längen-Mechanismus mehr,
sondern ein Wert-/Rückgabe-Fakt (`month0()` liefert `0..=11`, `find(..)` liefert
`≤ len`), also K3/K4. Für die 10 serde-Fälle gibt es innerhalb der Ränder keinen
Hebel: die Aufrufstellen widersprechen sich, und jede Annahme wäre für eine von
ihnen falsch.

### Prüfkette dieses Batches

1. `cargo test --bin keller-verify` — 230 Tests, 0 Fehler.
2. neue Fixture `tests/param_length` (7 Obligationen): 2 proved unter der Annahme,
   1 FAIL mit Zeuge `len = 4`, 1 undecided in der verweigerten Funktion, 3
   unmodellierte Aufrufergebnisse. Golden `tests/goldens/param_length.json`
   byte-identisch.
3. `tests\run_tests.cmd` — **223 PASS, 0 FAIL** (221 + 2 für den neuen Fall), darunter
   `[PASS] every case in tests\cases.txt was run` und die byte-identischen Goldens
   von `local_return`, `slice_length`, `enum_values` und `param_length`;
   `potency_probe` weiterhin 13 / 13 ohne WARN.
4. `scripts/progress-metric.py` — **kein Per-Case-Regress** gegen die eingefrorene
   Baseline, Korpus um zwei Fälle gewachsen (146 / 152 entschieden), `param_length`
   3 von 7 entschieden.
5. chrono / serde — Zahlen aus dem Abschnitt „Messung" oben.

Eine Falle beim Nachvollziehen: `tests/run_tests.cmd` ist in `.gitattributes` auf
`eol=crlf` festgelegt. Eine LF-only-Kopie der Datei lässt `cmd` einzelne
`call :label` nicht mehr finden („The system cannot find the batch label
specified"), der Lauf überspringt dann Fälle und `:check_case_table` meldet sie als
„never ran". Für einen sauberen Lauf muss die Datei CRLF haben.

## §7.2 Offene Frage 1 beantwortet, und ein Hebel, der zurückgebaut wurde

### O4 ist kein Zeitlimit (offene Frage 1, gemessen)

Derselbe chrono-Baum, einmal mit dem Standardbudget und einmal mit dem Vierfachen:

| Lauf | entschieden | proved | FAIL | offen | `Complex state` |
|---|---|---|---|---|---|
| `--solver-timeout 5000` | 422 / 515 | 369 | 53 | 93 | 23 |
| `--solver-timeout 20000` | 423 / 515 | 370 | 53 | 92 | 21 |

Von den 23 O4-Blöcken bleiben 21 bei `Complex state`; die vierfache Zeit kauft genau
eine Obligation. O4 ist damit **keine Budgetfrage**, sondern eine Formel- und damit
eine Modellfrage: ein höherer Timeout-Default ist kein Hebel, und ein
Eskalations-Retry (unbekannt → nochmal mit mehr Zeit) würde 20 Minuten Laufzeit für
ein „entschieden" bezahlen.

### K1c — die Wertmenge der Aufrufstellen: gebaut, gemessen, zurückgebaut

Die F5-Gruppe („`index < len`, `consumed ≤ 9`, `v < 100`") ist der zweite Teil
desselben Blockers wie K1: `fn digit(bytes: &[u8; 19], index: usize)` scheitert an
`index = 31`, obwohl **alle 14 Aufrufstellen Konstanten 0..18** übergeben. Der Body
kennt seinen Parameter nicht — seine Aufrufer schon, und zwar exakt.

Gebaut wurde deshalb:

* `summary::build_parameter_values` — je privater, nie adressgenommener Funktion die
  Menge der an ein Integer-Parameter übergebenen Konstanten; verworfen, sobald **eine**
  Aufrufstelle ein symbolisches Argument hat, das Argument kein Literal ist, der Typ
  kein unsigned Skalar ist oder die Menge 64 Werte überschreitet;
* `PathState::assume_parameter_values` — die Menge als Disjunktion `term == c` über
  genau den Symbol, den der Body liest; der `entry_guard` trägt sie, sichtbar als
  `[PASS] Call-site values in pick: i in {0, 1, 2} at all 3 call site(s) …`;
* Fixture `tests/param_values` mit allen drei Richtungen: `pick` (Aufrufe 0/1/2)
  **proved**, `pick_bad` (Aufrufe 0/3) **FAIL mit Zeuge `i = 3`**, `pick_symbolic`
  (ein symbolischer Aufruf) **ohne Annahme** und mit dem alten Verdikt. Die Fixture
  tat genau das.

Messung: chrono **FAIL 53 → 51**, proved 369 → 370, entschieden 421 / 515, serde
unverändert 193 / 228 (keine einzige Summary). Die zwei verschwundenen FAILs sind
`format::parse::digit (bb0)` (F5, Zeuge `index = 31`) und
`format::scan::nanosecond_fixed (bb4)` (F5, `digits ∈ {3,6,9}`); `digit` steht jetzt
als **undecided** mit „`_7` is read from `(*_1)[_2]`, which this analysis does not
model" — das ist die *echte* Ursache (O2) und nicht mehr ein Zeuge, den kein Aufrufer
erzeugen kann.

**Warum er zurückgebaut ist.** `tests\run_tests.cmd` wurde rot, 7 FAILs, und nicht an
Kleinigkeiten:

| Fall | was die Suite sah |
|---|---|
| `loop_fail` | erwartet exit 1, bekommen 0 — `accumulate(250, 6)` ist *ein* Aufruf mit Konstanten, also wurden `acc = 250` und `steps = 6` angenommen; der Überlauf der sechsten Runde verschwand aus dem Report |
| `nested_loop`, `loop_fail`, `helper_summary` | Golden-Diffs: der `entry_guard` ändert die Formel, die der Beweis trägt |
| `buggy-project` | der Bounds-Zeuge war nicht mehr `one-of-many`, sondern gepinnt |

Der erste Punkt ist der entscheidende: eine **verlorene FAIL-Obligation** ist genau
der Fehler, den §5/K4 verbietet, und er trat nicht an einem Randfall auf, sondern an
dem Fall, den die Suite als Regressionsnadel für die Schleifen-Analyse führt. Nach
§6 („Wenn Stufe 2 oder 3 rot wird, ist der Hebel falsch verdrahtet — dann nicht weiter
messen, sondern zurückbauen") ist der Hebel zurückgebaut: Code, Fixture, Zeilen in
`tests/cases.txt`, beiden Runnern und der README. Die Messung bleibt hier stehen.

**Was daraus folgt.** Ein exakter Wertesatz ist keine harmlose Annahme, sobald der
Körper eine Schleife hat: das Widening rechnet mit freien Parametern, und pinnt man
sie, verschwinden Zustände, die die Obligation braucht. Kommt der Hebel wieder, dann
nur für **zyklusfreie** Körper (wie S7 es für seine Vorbedingung schon verlangt), nur
für Funktionen ohne S7-Summary, und mit einer Fixture, die den `accumulate`-Fall als
Gegenprobe enthält.

### Nächster Hebel (benannt, nicht gebaut)

`(*_1)[_2]` — O2, **29 offene Obligationen**, davon 15 in `parse_rfc3339`, 3 in
`comment_2822`, 2 in `Parsed::to_naive_time`, 2 in `yo_to_cycle` — ist der Blocker,
den `digit` nach dem Rückbau sichtbar macht. Er ist radneutral (es wird ein Objekt
benannt, nichts angenommen) und der einzige, der O1 und O2 zusammen hebt: 23 der 29
O2-Fälle tragen einen Accessor oder `branch` als zweite Begründung, und O1 hat
dieselbe Wurzel an einem anderen Rvalue.

### Prüfkette dieses Schritts

1. `cargo test --bin keller-verify` — 230 Tests, 0 Fehler (auch nach dem Rückbau).
2. `tests\run_tests.cmd` — **223 PASS, 0 FAIL**, `[PASS] every case in tests\cases.txt
   was run`; die Goldens von `local_return`, `slice_length` und `param_length` sind
   byte-identisch, `potency_probe` 13 / 13 ohne WARN.
3. `scripts/progress-metric.py` — **kein Per-Case-Regress**, 146 / 152 entschieden.
4. chrono / serde — die Zahlen oben, mit dem K1b-Stand als Ausgangspunkt
   (chrono 422 / 515, 53 FAIL; serde 193 / 228, 6 FAIL).
5. Der K1c-Lauf ist als Messung dokumentiert, nicht als Zustand: der Baum enthält ihn
   nicht mehr.

## §7.3 O2 (Deref-Index-Lesen): geprüft und verworfen, bevor gebaut wurde

### Ausgangsmessung dieses Durchgangs

Derselbe Baum, frisch gemessen (5-s-Budget, `debug`):

| Korpus | entschieden | proved | FAIL | offen |
|---|---|---|---|---|
| chrono | **421 / 515** | 368 | 53 | 94 |
| serde | **193 / 228** | 187 | 6 | 35 |

Der in §7.1 notierte Stand „422 / 369" ist Solver-Streuung an der 5-s-Grenze; die
Zahlen oben sind reproduzierbar und sind der Vergleichspunkt für alles Weitere.

### Was von O2 übrig ist: 5 Einträge, nicht 29

Die Bucket-Zahl aus §1 (O2 = 29, davon 15 in `parse_rfc3339`) ist **veraltet**. Im
heutigen Report tragen noch **5** offene Obligationen eine `(*_p)[_i]`-Lesung, in
**4** Funktionen:

| Funktion | Zahl | Objekt | Klasse |
|---|---|---|---|
| `naive::date::yo_to_cycle` (bb3, bb4) | 2 | `YEAR_DELTAS` (konstante Tabelle, `&[i32; 13]`) | `overflow` (Add/Sub) |
| `naive::internals::Mdf::ordinal` (bb3) | 1 | `MDL_TO_OL` (konstante Tabelle) | `overflow` (Sub) |
| `format::scan::number::{closure#0}` (bb0) | 1 | Zeiger auf einen Zähler | `overflow` (Sub) |
| `format::parse::digit` (bb5) | 1 | `bytes: &[u8; 19]` — **Aufruferdaten** | `overflow` (Sub) |

Die **15** `parse_rfc3339`-Einträge sind heute keine Deref-Index-Fälle mehr: ihre
erste Begründung ist `((_70 as Continue).0: u8)`, also das Nutzlast-Lesen eines
`Result` aus einem Aufruf, dessen Rückgabe nicht modelliert ist (`Try::branch` +
`digit`s Rückgabe) — das ist die in §1 schon benannte **O3-Kopplung**, nicht O2.

Entscheidend für die Machbarkeit: **alle fünf sind `overflow`-Obligationen über den
gelesenen Wert**, keine Bounds-Checks. Es fehlt also nicht der *Bereich*, sondern die
*Schranke des Werts*.

### Warum „Herkunft benennen" allein nicht trägt

Eine benannte Herkunft liefert genau einen Wert: ein frisches Symbol vom Typ des
Elements, beschränkt auf den Typ (`u8`, `i32`). Für die fünf Fälle heißt das:

* `digit` (bb5): `elem - b'0'`. Ein freier `u8` kann `48` unterschreiten ⇒ die
  Obligation wird **entscheidbar falsch** (FAIL), nicht wahr.
* `Mdf::ordinal` (bb3): `v - 1`. Ein freier `i32` kann `i32::MIN` sein ⇒ FAIL.
* `yo_to_cycle` (bb3/bb4): `… + YEAR_DELTAS[y]` mit freiem `y` ⇒ FAIL.

Ein FAIL mit einem Zeugen, den die Invarianten der Crate ausschließen, ist genau der
Rückschritt, den §2 (F4) und §5/K4 beschreiben. Herkunft-Benennen ist damit
**radneutral, aber nicht entscheidend**: es macht aus „offen, mit Grund" ein „FAIL mit
falschem Zeugen". Deshalb wurde dieser Weg in diesem Durchgang **nicht gebaut** — es
gibt keinen Code-Stand, der zurückgebaut werden müsste, und die Suite ist unverändert
grün (Prüfkette unten).

### Was stattdessen tragen würde (benannt, nicht gebaut)

Nicht die *Herkunft*, sondern der **Inhalt** der konstanten Tabellen:

* `MDL_TO_OL` enthält nur Werte ≥ 28 ⇒ `v - 1` ist beweisbar, sobald der Tabellenwert
  als `ite`-Kette über die 13 bekannten Elemente im Zustand steht (die Obligation
  zerfällt in 13 entscheidbare Fälle).
* `YEAR_DELTAS` enthält `0..=365`; dieselbe Faltung macht die Add/Sub-Obligationen in
  `yo_to_cycle` zumindest teilweise entscheidbar.
* Für `digit` hilft keine Faltung (Aufruferdaten). Dort hilft nur, das Prädikat zu
  modellieren, das den Wert bewacht: `u8::is_ascii_digit` ist `(b >= 48) & (b <= 57)`,
  und der Zweig, der es prüft, ist der Zweig, der `elem - b'0'` rechnet.

Beides ist radneutral (Tabelleninhalt ist Programmkonstante; das Prädikat ist exakt),
beides braucht eine Gegenprobe (Tabelle mit `0`-Eintrag; Prädikat im falschen Zweig),
und beides ist ein eigener Batch. **K4 (Typ-Invarianten, 42 FAILs in F1–F4) bleibt der
große Hebel** und braucht die Ableitung aus den Konstruktoren plus Gegenprobe-Fixture;
er wurde hier bewusst nicht halb angefangen — eine halb gebaute Invariante erzeugt
falsche PASS, und das ist der eine Fehler, der teurer ist als jeder offene Fall.

### Prüfkette dieses Durchgangs

1. `cargo test --bin keller-verify` — 230 Tests, 0 Fehler.
2. `testsun_tests.cmd` — **223 PASS, 0 FAIL**, `[PASS] every case in tests\cases.txt was run`.
3. `scripts/progress-metric.py` — **kein Per-Case-Regress** gegen die eingefrorene Baseline.
4. chrono / serde — die Tabelle oben; serde unverändert 193 / 228 bei 6 FAIL.
5. Kein Code geändert ⇒ kein Golden berührt, kein Rückbau nötig.
