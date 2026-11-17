import io, re

P = 'DEV/LANGUAGE_AUDIT_HANDOFF.md'
with io.open(P, encoding='utf-8', newline='') as f:
    b = f.read()
crlf = '\r\n' in b
s = b.replace('\r\n', '\n')

start = '- **`java` (`'
i = s.index(start)
# Abschnitt endet beim nächsten Sprach-Bullet auf gleicher Ebene
m = re.search(r'\n- \*\*`(swift|c|cpp|kotlin|scala|go|csharp|asm|php|ruby|zig|dart|powershell|r|bash|lua|luau|sql|ts)` \(', s[i:])
j = i + m.start() + 1

JAVA_NEW = '''- **`java` (`35490/45285 = 78.37%`, `9795` Findings — 1645 Dateien, 9502 Funktionen, TheAlgorithms/Java, zwei Läufe key-identisch):**
  - **Frische Baseline (dieser Block, vor jeder Änderung): `35422/45285 = 78.22%` · `9863`** — Klassen: `java-npe` **5873**, `java-array-oob` **3606**, `java-div-by-zero` **194**, `java-negative-array-size` **160**, `java-class-cast` **30**. Die Verdict-Verteilung ist der eigentliche Befund: nur **66** `proved-defect`, **9797** `possible` — die Masse sind ungeprüfte Parameter-Verträge, keine nachgewiesenen Defekte.
  - **Behobene Ursache (dieser Block: `35422/45285` · `9863` → `35490/45285` · `9795`; +68 Beweise, −68 Findings, 0 neue, Obligations unverändert `45285`, zwei Läufe key-identisch = 8969 Keys, `java::` grün):**
    - **Paket-Präfixe sind keine Werte:** `java.util.Objects.requireNonNull(x)` und `org.junit.Assert.assertEquals(…)` erzeugten „Null pointer dereference: `'java'`/`'org'`" — der Kopf eines qualifizierten Namens ist ein Paket, keine Referenz, und kann nie `null` sein. Der NPE-Check beweist jetzt undeclared Namen aus `java|javax|jdk|sun|org|com|net|edu|io|de|it`, wenn sie weder lokal noch Feld sind (`is_package_prefix`). Test `test_package_prefix_is_not_a_dereference`: `java.util…`/`org.junit…` sind bewiesen, die Dereferenz eines echten Parameter-Objekts (`n.val`) bleibt Finding.
    - **Verifiziert, dass die übrigen Verdachtsmuster bereits sound sind (Proben, nicht geändert):** `for (int i = 0; i < a.length; i++) a[i]` ist bewiesen (auch mit `new int[5]`); `if (n == null) return …; n.field` (früher `return`), `if (n == null) throw …`, `n == null ? 0 : n.field`, `Objects.requireNonNull(n); n.field`, `if (n == null || n.next == null) return; n.next.field` sind alle bewiesen; `c[i]` mit `for (i = from; …)` bleibt Finding (bei negativem `from` echt), `i <= d.length` ist `proved-defect`. Feld-Initialisierung (`private final Node head = new Node()`), Konstruktor-Zuweisung (`tail = new Node()`), `static final int MOD` als Divisor und `new`-Locals sind ebenfalls bewiesen — deshalb ist keine weitere große Fehlklasse in diesen Mustern.
  - **Restprofil (9795, ehrlich):** `java-npe` **5805** — Top-Ziele sind Methoden-Parameter (`array` 266, `arr` 190, `cache` 178, `node` 171, `matrix` 81, `graph` 73) plus 971 „chained method call" (`Map.get`/`Optional.get` sind per Vertrag nullable; eine Whitelist wäre Heuristik). `java-array-oob` **3606** — 2808 Zugriffe mit freiem Index auf Parameter-Arrays (`arr[j]`, `isVisited[u]`, `adjList[u]`), 720 konstante Indizes auf Arrays unbekannter Länge (`prevKey[3]`, `SBOX[byte]`; `byte` ist vorzeichenbehaftet, eine 0..255-Regel greift nicht), Rest `dp[i+1]`-Ausdrücke ohne Pfad-Schlüssel. `java-div-by-zero` **194** (Parameter wie `n`/`num`/`size`/`maxElement` ohne Vorbedingung), `java-negative-array-size` **160** (`new Type[queens]`, nackte Identifier), `java-class-cast` **30** (ungeschützte Downcasts auf echte Typen, z. B. `(String) o`).
  - **Warum keine 99 % in diesem Frontend:** die Masse sind ungeprüfte Verträge über Methoden-Parameter; „beweisen" ließe sich das nur mit `@Nullable`/Vorbedingungs-Annotationen, die der Korpus nicht hat, oder mit Interprozedur-Verträgen (Caller-Argumente), die das AST-Frontend nicht führt. Alle 9795 Findings verschwänden ausschließlich durch Nichtprüfen; 66 sind nachgewiesen (`proved-defect`).
'''

s = s[:i] + JAVA_NEW + s[j:]

old_row = re.search(r'\| \d+ \| `java` \| `35710/45285 = 78\.86%` \| `9575` \| 2 \|', s)
if old_row:
    s = s[:old_row.start()] + '| 9 | `java` | `35490/45285 = 78.37%` | `9795` | 2 |' + s[old_row.end():]
else:
    m2 = re.search(r'\| \d+ \| `java` \| [^|]*\| [^|]*\|', s)
    s = s[:m2.start()] + '| 9 | `java` | `35490/45285 = 78.37%` | `9795` | 2 |' + s[m2.end():]

if crlf:
    s = s.replace('\n', '\r\n')
with io.open(P, 'w', encoding='utf-8', newline='') as f:
    f.write(s)
print('handoff java updated')
