import io, sys, re

P = 'DEV/LANGUAGE_AUDIT_HANDOFF.md'

with io.open(P, encoding='utf-8', newline='') as f:
    b = f.read()
crlf = '\r\n' in b
s = b.replace('\r\n', '\n')

CPP_OLD_START = '- **`cpp` (`1046/1281 = 81.65%`, `235` Findings'
java_start = '- **`java` (`'

i = s.index(CPP_OLD_START)
j = s.index(java_start)
old_cpp = s[i:j]

CPP_NEW = '''- **`cpp` (`1092/1285 = 84.98%`, `193` Findings — C++-Algorithmen-Korpus, 372 Dateien, 2285 Funktionen, zwei Audit-Läufe key-identisch):**
  - **Erledigt (dieser Block: `1046/1281` · `235` → `1092/1285` · `193`; +46 Beweise, −42 Findings, keine neuen Fehlbehauptungen, `cpp::` 16/16 grün, 3 neue Tests):**
    - **Casts sind keine Divisor-Variablen:** `x / static_cast<double>(d)` meldete `static_cast` als Divisor; `rand() / static_cast<double>(RAND_MAX)` war ein Fake-Finding. Der Scanner wickelt jetzt Cast-Wrapper ab (`static_cast<T>`/`const_cast`/`reinterpret_cast`/`dynamic_cast`, C-Style `(double)x`, geschachtelte Template-Argumente) und zwar **nur für Gleitkomma-Ziele**: `double`/`float` erhalten die Nicht-Null-Eigenschaft des Operanden, ganzzahlige Casts nicht — `static_cast<uint8_t>(256) == 0` bei Operand 256, deshalb bleibt dort der ganze Cast der Divisor und ungeprüft (sound, kein Scheinbeweis). Test `test_cpp_divisor_casts_constants_and_guards`.
    - **Datei-Konstanten werden aufgelöst:** `const`/`constexpr`/`static`-Skalare und `#define NAME <int>` mit Literal-Initialisierer (`MOD`, `SPAN`, `N`, `LIMS`, `M_GOLDEN_RATIO`) sind unveränderlich; ein Nicht-Null-Wert beweist den Divisor, `0` ist `proved-defect`. Ein gleichnamiger lokaler Parameter **schattet** die Konstante (Gegenprobe im Test). `collect_file_int_constants` + `set_file_constants`.
    - **Ein `Null`-Zustand überlebt keine Zuweisung mehr:** `Node *temp = nullptr; … temp = head[i];` meldete weiter „pointer 'temp' is null" (chaining.cpp, rb_tree.cpp, tree_234.cpp). Neu: Zuweisung von einem geprüften Zeiger ⇒ `NonNull`, von einem unbekannten Ausdruck — auch wenn er nicht parst (Index-Ausdruck, Cast) — ⇒ `Unknown`. Ein literal `p = nullptr; p->data` bleibt `proved-defect` (Gegenprobe).
    - **Ein ausgewerteter Guard beweist seinen Divisor:** `for (uint64_t i = 5; n / i >= 1; i *= 5)` — der Guard wurde ausgewertet, also ist `i != 0`; im Rumpf ist `n / i` damit bewiesen (count_of_trailing_ciphers_in_factorial_n.cpp). Ohne Guard bleibt `n / d` ein Finding (Gegenprobe).
    - **Container-Größe überlebt keine Totalzuweisung:** `std::vector<int> v; v = convexHull(...)` / `v = w` behielt Größe 0 und produzierte „bounds [0, 0)"-Zeugen (graham_scan, jarvis, iterative_tree_traversals). Neu: `v = call`/`v = name` entfernt die gemerkte Größe. Ein Schreiben in einen wirklich leeren Vektor (`std::vector<int> e; e[i] = 3;`) bleibt `proved-defect` (Gegenprobe).
    - **OOB-Behauptung braucht eine gemessene Indexdomäne:** der SMT-Zweig fragte mit freien Indexvariablen und bekam Zeugen wie `i=32` auf einem 5-Elemente-Vektor. Neu: `i` muss ein gemessenes Intervall haben (oder der Ausdruck bitweise beschränkt sein). `for (i < v.size())` bleibt bewiesen, `v(5)` mit freiem `j` bleibt `possible-defect` (Test `test_cpp_oob_needs_measured_index`).
    - **Inventur:** Beweise **+46**, Obligations **+4** (1281 → 1285, weil die Cast-Zweige jetzt echte Prüfstellen statt Phantom-Namen sind); kein Beweis wurde durch Streichen einer Prüfstelle ersetzt. Die 8 zusätzlichen Obligations sind die zuvor verschluckten `static_cast`-Divisionen.
  - **Sackgassen (belegt, bewusst nicht gebaut):**
    - **Frühe-`return`-Guard als Beweis (`~8` Kandidaten):** `if (temp[row][row] == 0) { … return; } double divisor = temp[row][row]; … / divisor` (hill_cipher, ordinary_least_squares). `finalize_closed_if` merged nach dem `if` gegen `pre_if_env` und wirft die Negation des Guards weg; ein sauberer Fix braucht die Refinement-Verknüpfung über den `return`-Ausgang (nicht angefangen, dokumentiert).
    - **Schleifengetragener Null-Zustand (5):** `q = p` im `while (p != NULL)` (rb_tree `insert`), `tail` in `sublist_search`, `t` in `selectionsortlinkedlist`. Der Loop-Kopf kennt nur den Eintrittszustand, nicht den Rückkanten-Zustand; ohne Loop-Invariante ist „ist null" nicht widerlegbar.
    - **`iterator-invalidation` (2, a_star_search):** `open_list.emplace(...)` im `if`-Zweig, `(*iter)->depth = …` im `else if`-Zweig — die Zweige schließen sich aus, der Check ist pfadinsensitiv. Ein Fix braucht Zweig-Exklusivität, nicht nur Reihenfolge.
    - **`mod`/`c`/`p` (42):** Modulus-Parameter modularer Helfer (`power(x, y, mod)`) ohne Vorbedingung im Code — interprozedurale Werteverträge fehlen im zeilenbasierten Frontend.
  - **Verbleibende Top-Cluster:** `cpp-div-by-zero` **140** (`mod` 20, `c` 14, `n` 11 als Member-Zähler, `totalSize` 8 als im ctor gesetzte Feldgröße, `p` 8), `cpp-vector-oob` **46** (10× Schreiben in einen wirklich leeren Vektor, 36 freie Indizes), `cpp-null-deref` **5**, `cpp-iterator-invalidation` **2**.
  - **Warum keine 99 %:** 42 der 140 Divisionen sind Modulus-*Parameter* ohne Vertrag, 11 sind Member-Zähler (leer ⇒ 0), 8 Feldgrößen aus dem Konstruktor — sie verschwänden nur durch Nichtprüfen, nicht durch Beweisen. Dazu 36 freie Indizes und 5 schleifengetragene Zeigerzustände, die ohne Invarianten-/Vertragsmodell nicht beweisbar sind.
'''

s = s[:i] + CPP_NEW + s[j:]

# Tabellenzeile cpp
old_row = '| 8 | `cpp` | `1046/1281 = 81.65%` | `235` | 2 |'
if old_row in s:
    s = s.replace(old_row, '| 8 | `cpp` | `1092/1285 = 84.98%` | `193` | 2 |')
else:
    m = re.search(r'\| \d+ \| `cpp` \| [^|]*\| [^|]*\|', s)
    s = s[:m.start()] + '| 8 | `cpp` | `1092/1285 = 84.98%` | `193` | 2 |' + s[m.end():]

if crlf:
    s = s.replace('\n', '\r\n')
with io.open(P, 'w', encoding='utf-8', newline='') as f:
    f.write(s)
print('handoff cpp updated')
