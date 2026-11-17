import io, sys

TESTS = r'''
    /// A cast is not a variable: `x / static_cast<double>(d)` divides by `d`,
    /// file-wide integer constants are known values, and a guard that evaluates
    /// `n / i` proves `i != 0` for the branch body. Every rule keeps its
    /// counter-proof: a zero constant, a shadowing parameter, an unguarded
    /// divisor and a divisor that is only a parameter stay findings.
    #[test]
    fn test_cpp_divisor_casts_constants_and_guards() {
        let code = r#"
            const int MOD = 1000000007;
            #define SPAN 16
            #define ZERO_DIVISOR 0

            int by_cast_of_constant(int x) {
                return static_cast<double>(x) / static_cast<double>(RAND_MAX);
            }
            int by_const(int x) {
                return x % MOD;
            }
            int by_define(int x) {
                return x % SPAN;
            }
            int by_zero_define(int x) {
                return x % ZERO_DIVISOR;
            }
            int by_param(int x, int d) {
                return x / static_cast<double>(d);
            }
            int shadowed(int MOD) {
                return 42 % MOD;
            }
            int guarded_loop(uint64_t n) {
                uint64_t count = 0;
                for (uint64_t i = 5; n / i >= 1; i *= 5) {
                    count += static_cast<uint64_t>(n) / i;
                }
                return count;
            }
            int unguarded(int n, int d) {
                return n / d;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.set_file_constants(analyzer::collect_file_int_constants(code));
        analyzer.analyze_tu(&tu);

        let divs: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-div-by-zero")
            .collect();
        assert_eq!(
            divs.len(),
            4,
            "expected 4 real divisor findings, got: {:?}",
            analyzer.findings
        );
        // The constant `0` is a defect; a parameter named `MOD` shadows the
        // file-wide constant; the cast operand `d` and `n / d` stay unproven.
        assert!(
            divs.iter().any(|f| f.message.contains("ZERO_DIVISOR")
                && f.verdict == "proved-defect"),
            "zero constant: {:?}",
            analyzer.findings
        );
        assert!(
            divs.iter()
                .any(|f| f.message.contains("divisor 'MOD'") && f.line == 22),
            "shadowing parameter: {:?}",
            analyzer.findings
        );
        assert!(
            divs.iter().any(|f| f.message.contains("divisor 'd'")),
            "cast operand: {:?}",
            analyzer.findings
        );
        // No finding may name a cast target type as the divisor.
        assert!(
            divs.iter()
                .all(|f| !f.message.contains("divisor 'static_cast'")),
            "cast name leaked: {:?}",
            analyzer.findings
        );
        assert!(divs.iter().all(|f| f.line != 24), "guarded loop: {:?}", analyzer.findings);
        assert!(
            analyzer.obligations_proved_safe >= 4,
            "proved: {}",
            analyzer.obligations_proved_safe
        );
    }

    /// A pointer that is reassigned is not still null, and a vector whose
    /// contents were replaced wholesale has no remembered size. Both
    /// counter-cases (a literal null dereference, a write into an empty
    /// vector) must stay findings.
    #[test]
    fn test_cpp_stale_null_and_container_size_reset() {
        let code = r#"
            #include <vector>
            struct Node {
                int data;
                Node *next;
            };
            void walk(Node **head, int i) {
                Node *temp = nullptr;
                if (!head[i]) {
                    return;
                }
                temp = head[i];
                while (temp != nullptr) {
                    temp = temp->next;
                }
            }
            void deref_null() {
                Node *p = nullptr;
                p->data = 1;
            }
            int first_of(std::vector<int> &w) {
                std::vector<int> v;
                v = w;
                return v[3];
            }
            void write_empty(int i) {
                std::vector<int> e;
                e[i] = 3;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);

        let nulls: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-null-deref")
            .collect();
        assert_eq!(
            nulls.len(),
            1,
            "only the literal null dereference is a defect: {:?}",
            analyzer.findings
        );
        assert!(nulls[0].message.contains("'p'"), "{:?}", analyzer.findings);

        let oobs: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-vector-oob")
            .collect();
        assert_eq!(
            oobs.len(),
            1,
            "writing into the empty vector is the only bounds defect: {:?}",
            analyzer.findings
        );
        assert!(oobs[0].message.contains("'e'"), "{:?}", analyzer.findings);
    }

    /// An out-of-bounds claim needs a measured index domain: with a free index
    /// variable Z3 can always pick a counter-example, while a guard that ties
    /// the index to the size is a real proof.
    #[test]
    fn test_cpp_oob_needs_measured_index() {
        let code = r#"
            #include <vector>
            void free_index(std::vector<int> &a, int j) {
                a[j] = 1;
            }
            void loop_guarded(std::vector<int> &b) {
                for (std::size_t i = 0; i < b.size(); i++) {
                    b[i] = 2;
                }
            }
            void literal_size(int j) {
                std::vector<int> c(5);
                c[j] = 3;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);

        let oobs: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-vector-oob")
            .collect();
        // The free index on `a` and on `c` stays a finding; the guarded loop
        // over `b` is proved.
        assert_eq!(oobs.len(), 2, "findings: {:?}", analyzer.findings);
        assert!(
            oobs.iter().all(|f| f.verdict == "possible-defect"),
            "no witness from an unmeasured domain: {:?}",
            analyzer.findings
        );
        assert!(
            !oobs.iter().any(|f| f.message.contains("'b'")),
            "guarded loop flagged: {:?}",
            analyzer.findings
        );
    }
'''

p = 'src/cpp/mod.rs'
with io.open(p, encoding='utf-8', newline='') as f:
    b = f.read()
crlf = '\r\n' in b
s = b.replace('\r\n', '\n')
assert s.rstrip().endswith('}')
idx = s.rstrip().rfind('}')
s = s[:idx] + TESTS.lstrip('\n') + '}\n'
if crlf:
    s = s.replace('\n', '\r\n')
with io.open(p, 'w', encoding='utf-8', newline='') as f:
    f.write(s)
print('tests added')
