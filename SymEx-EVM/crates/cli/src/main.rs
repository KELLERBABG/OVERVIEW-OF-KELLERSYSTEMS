use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use symbolic_execution_core::testgen::{foundry, replay_witness_with_summaries, WitnessReplay};
use symbolic_execution_core::{AnalysisConfig, AnalysisEngine, AnalysisReport};
use symbolic_execution_core::{InterfaceKind, U256};

#[derive(Parser)]
#[command(
    name = "symex",
    version,
    about = "Evidence-oriented EVM bytecode analysis (partial detector coverage)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
    #[arg(short, long, global = true)]
    verbose: bool,
    #[arg(long, global = true, value_enum, default_value = "human")]
    format: OutputFormat,
}
#[derive(Clone, Copy, ValueEnum)]
enum OutputFormat {
    Human,
    Json,
    Sarif,
}
#[derive(Subcommand)]
enum Commands {
    Analyze(AnalyzeArgs),
    Scan(ScanArgs),
    Gas(GasArgs),
    Verify(VerifyArgs),
    Explain(ExplainArgs),
    Testgen(TestgenArgs),
    Flashloan(FlashloanArgs),
    Detectors,
    Version,
}
#[derive(Args)]
struct AnalyzeArgs {
    #[arg(short, long)]
    input: PathBuf,
    #[arg(short, long)]
    function: Vec<String>,
    #[arg(long,default_value_t=1024,value_parser=clap::value_parser!(u32).range(1..=100_000))]
    max_depth: u32,
    #[arg(long,default_value_t=300,value_parser=clap::value_parser!(u64).range(1..=3600))]
    timeout: u64,
    #[arg(long,default_value_t=64,value_parser=clap::value_parser!(u16).range(4..=4096))]
    calldata_size: u16,
    #[arg(long, value_name = "ADDR:KIND")]
    summary: Vec<String>,
}
#[derive(Args)]
struct ScanArgs {
    #[arg(short, long)]
    input: PathBuf,
    #[arg(short, long)]
    detector: Vec<String>,
}
#[derive(Args)]
struct GasArgs {
    #[arg(short, long)]
    input: PathBuf,
    #[arg(long,default_value_t=30_000_000,value_parser=clap::value_parser!(u64).range(21_000..))]
    block_gas_limit: u64,
}
#[derive(Args)]
struct VerifyArgs {
    input: PathBuf,
    #[arg(long,default_value="strict",value_parser=["strict"])]
    profile: String,
    #[arg(long)]
    sarif: Option<PathBuf>,
    #[arg(long)]
    baseline: Option<PathBuf>,
    #[arg(long, requires = "baseline")]
    update_baseline: bool,
}
#[derive(Args)]
struct TestgenArgs {
    #[command(flatten)]
    analyze: AnalyzeArgs,
    #[arg(short, long)]
    output: PathBuf,
    #[arg(long,value_parser=clap::value_parser!(u64).range(1..))]
    gas_limit: Option<u64>,
}
#[derive(Args)]
struct ExplainArgs {
    #[command(flatten)]
    analyze: AnalyzeArgs,
    #[arg(long,value_parser=clap::value_parser!(u64).range(1..))]
    gas_limit: Option<u64>,
}
const EXPLAIN_REPLAY_GAS_CAP: u64 = 10_000;
#[derive(Args)]
struct FlashloanArgs {
    #[arg(long, value_parser = parse_u256)]
    reserve0: U256,
    #[arg(long, value_parser = parse_u256)]
    reserve1: U256,
    #[arg(long, value_parser = parse_u256)]
    reference_price: U256,
    #[arg(long, default_value = "1", value_parser = parse_u256)]
    price_scale: U256,
    #[arg(long, default_value_t = 5000, value_parser = clap::value_parser!(u64).range(1..=10_000))]
    threshold_bps: u64,
    #[arg(long, value_parser = parse_u256)]
    max_trade: U256,
    #[arg(long, default_value_t = 20_000, value_parser = clap::value_parser!(u64).range(1..=300_000))]
    timeout: u64,
}
fn parse_u256(s: &str) -> Result<U256, String> {
    let s = s.trim();
    let (digits, radix) = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => (hex, 16u64),
        None => (s, 10u64),
    };
    if digits.is_empty() || digits.len() > 64 {
        return Err(format!("Invalid 256-bit value '{s}'"));
    }
    let mut acc = U256::ZERO;
    for c in digits.chars() {
        let d = c
            .to_digit(radix as u32)
            .ok_or_else(|| format!("Invalid 256-bit value '{s}'"))?;
        acc = acc
            .wrapping_mul(U256::from(radix))
            .wrapping_add(U256::from(d as u64));
    }
    Ok(acc)
}
fn fmt_u256(value: U256) -> String {
    let hex = format!("{value:x}");
    let trimmed = hex.trim_start_matches('0');
    format!("0x{}", if trimmed.is_empty() { "0" } else { trimmed })
}
fn main() {
    let cli = Cli::parse();
    if cli.verbose {
        tracing_subscriber::fmt::init();
    }
    match run(cli) {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("[symex] {error}");
            std::process::exit(2);
        }
    }
}
fn run(cli: Cli) -> Result<i32, String> {
    let mut config = AnalysisConfig::default();
    let mut selected = Vec::new();
    let mut sarif_path = None;
    let mut verify = false;
    let mut baseline_path = None;
    let mut update_baseline = false;
    let mut testgen_output = None;
    let mut explain = false;
    let mut explain_gas_limit = None;
    let input = match cli.command {
        Commands::Detectors => {
            for detector in symbolic_execution_core::VulnerabilityScanner::new().detectors {
                println!("{}", detector.name());
            }
            return Ok(0);
        }
        Commands::Version => {
            println!("SymEx-EVM {}", symbolic_execution_core::VERSION);
            return Ok(0);
        }
        Commands::Flashloan(args) => return emit_flashloan(&args, cli.format),
        Commands::Analyze(args) => {
            configure_analysis(&mut config, &args)?;
            args.input
        }
        Commands::Explain(args) => {
            configure_analysis(&mut config, &args.analyze)?;
            explain = true;
            explain_gas_limit = args.gas_limit;
            args.analyze.input
        }
        Commands::Testgen(args) => {
            configure_analysis(&mut config, &args.analyze)?;
            if let Some(limit) = args.gas_limit {
                config.gas_config.block_gas_limit = limit;
            }
            testgen_output = Some(args.output);
            args.analyze.input
        }
        Commands::Scan(args) => {
            selected = args.detector;
            args.input
        }
        Commands::Gas(args) => {
            config.gas_config.block_gas_limit = args.block_gas_limit;
            args.input
        }
        Commands::Verify(args) => {
            verify = true;
            sarif_path = args.sarif;
            baseline_path = args.baseline;
            update_baseline = args.update_baseline;
            args.input
        }
    };
    let bytecode = load_bytecode(&input)?;
    let mut engine = AnalysisEngine::with_config(config);
    if !selected.is_empty() {
        let normalize = |name: &str| {
            name.to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
        };
        for name in &selected {
            if !engine
                .scanner
                .detectors
                .iter()
                .any(|d| normalize(d.name()) == normalize(name))
            {
                return Err(format!(
                    "Unknown detector '{name}'; use detectors to list supported names"
                ));
            }
        }
        engine.scanner.detectors.retain(|d| {
            selected
                .iter()
                .any(|name| normalize(d.name()) == normalize(name))
        });
    }
    let report = engine.analyze_bytecode(&bytecode);
    if let Some(output) = testgen_output {
        return emit_testgen(&report, &bytecode, &engine.config, &output, cli.format);
    }
    if explain {
        return emit_explain(
            &report,
            &bytecode,
            &engine.config,
            &input,
            cli.format,
            explain_gas_limit,
        );
    }
    let summary = summary(&report, &input);
    if let Some(path) = sarif_path {
        write_new(
            &path,
            &serde_json::to_string_pretty(&sarif(&report, &input)).map_err(|e| e.to_string())?,
        )?;
    }
    match cli.format {
        OutputFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        ),
        OutputFormat::Sarif => println!(
            "{}",
            serde_json::to_string_pretty(&sarif(&report, &input)).map_err(|e| e.to_string())?
        ),
        OutputFormat::Human => {
            println!("SymEx-EVM analysis: {}", input.display());
            println!(
                "{} bytes; {} paths; {} visited states; {} findings",
                bytecode.len(),
                report.exploration.paths_explored,
                report.exploration.states_visited,
                report.vulnerabilities.vulnerabilities.len()
            );
            for finding in &report.vulnerabilities.vulnerabilities {
                println!(
                    "[{}] {} at {}\n  {}\n  {}",
                    finding.severity,
                    finding.name,
                    finding.location,
                    finding.description,
                    finding.evidence
                );
            }
            for gas in &report.gas_results {
                println!(
                    "Observed gas: {}..{} (not a global upper bound)",
                    gas.min_gas, gas.max_gas
                );
            }
            for limitation in &report.limitations {
                println!("Limitation: {limitation}");
            }
            println!("Verification: inconclusive (no full safety proof)");
        }
    }
    if verify {
        if let Some(path) = baseline_path {
            return verify_baseline(&report, &bytecode, &path, update_baseline);
        }
        if report
            .vulnerabilities
            .vulnerabilities
            .iter()
            .any(|v| v.name == "GasExhaustionDoS")
        {
            Ok(1)
        } else {
            Ok(2)
        }
    } else {
        Ok(0)
    }
}
fn emit_flashloan(args: &FlashloanArgs, format: OutputFormat) -> Result<i32, String> {
    use symbolic_execution_core::{
        analyze_price_manipulation, ConstantProductPool, ManipulationQuery, ManipulationVerdict,
        PriceThreshold,
    };
    let query = ManipulationQuery {
        pool: ConstantProductPool::new(args.reserve0, args.reserve1),
        reference_price: args.reference_price,
        price_scale: args.price_scale,
        threshold: PriceThreshold::basis_points(args.threshold_bps),
        max_trade: args.max_trade,
    };
    let verdict = analyze_price_manipulation(&query, args.timeout);
    let (code, label) = match &verdict {
        ManipulationVerdict::Feasible { .. } => (1, "feasible"),
        ManipulationVerdict::Infeasible { .. } => (0, "infeasible"),
        ManipulationVerdict::Inconclusive => (2, "inconclusive"),
    };
    const NOTE: &str = "Axiomatic fee-free constant-product model of a conforming pair; a feasible price move is not a confirmed end-to-end exploit against deployed bytecode.";
    match format {
        OutputFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "verdict": label,
                "result": verdict,
                "reserve0": fmt_u256(args.reserve0),
                "reserve1": fmt_u256(args.reserve1),
                "reference_price": fmt_u256(args.reference_price),
                "price_scale": fmt_u256(args.price_scale),
                "threshold_bps": args.threshold_bps,
                "max_trade": fmt_u256(args.max_trade),
                "note": NOTE,
            }))
            .map_err(|e| e.to_string())?
        ),
        _ => {
            println!("Flash-loan price-manipulation analysis (constant-product model)");
            match &verdict {
                ManipulationVerdict::Feasible { min_trade, smt } => {
                    println!("Verdict: FEASIBLE — a single swap can push the spot price past the threshold within budget");
                    println!(
                        "  Minimum trade (closed-form lower bound): {}",
                        fmt_u256(*min_trade)
                    );
                    println!("  SMT cross-check: {smt:?}");
                }
                ManipulationVerdict::Infeasible { min_trade } => {
                    println!(
                        "Verdict: INFEASIBLE — budget is below the minimum manipulating trade"
                    );
                    println!("  Minimum trade required: {}", fmt_u256(*min_trade));
                }
                ManipulationVerdict::Inconclusive => {
                    println!("Verdict: INCONCLUSIVE — solver could not decide and no closed-form bound applies");
                }
            }
            println!("Note: {NOTE}");
        }
    }
    Ok(code)
}
fn verify_baseline(
    report: &AnalysisReport,
    bytecode: &[u8],
    path: &Path,
    update: bool,
) -> Result<i32, String> {
    use symbolic_execution_core::baseline::{contract_hash, Baseline};
    let findings = &report.vulnerabilities.vulnerabilities;
    if update {
        let baseline = Baseline::from_findings(bytecode, findings);
        let text = serde_json::to_string_pretty(&baseline).map_err(|e| e.to_string())?;
        std::fs::write(path, text)
            .map_err(|e| format!("Cannot write baseline {}: {e}", path.display()))?;
        println!(
            "Recorded {} accepted finding(s) in {}",
            baseline.accepted.len(),
            path.display()
        );
        return Ok(0);
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Cannot read baseline {}: {e}", path.display()))?;
    let baseline = Baseline::parse(&text)?;
    if baseline.contract_hash != contract_hash(bytecode) {
        println!(
            "Note: baseline contract hash differs from the analyzed bytecode; accepted findings may be stale."
        );
    }
    let new = baseline.new_findings(findings);
    if new.is_empty() {
        println!(
            "Audit gate: no new findings vs baseline ({} accepted). This is a regression check, not a safety proof; verification remains inconclusive.",
            baseline.accepted.len()
        );
        Ok(0)
    } else {
        println!("Audit gate: {} new finding(s) not in baseline:", new.len());
        for finding in &new {
            println!(
                "  [{}] {} at pc {}",
                finding.severity, finding.name, finding.pc
            );
        }
        Ok(1)
    }
}
fn configure_analysis(config: &mut AnalysisConfig, args: &AnalyzeArgs) -> Result<(), String> {
    config.explorer_config.max_depth = args.max_depth as usize;
    config.explorer_config.timeout_secs = args.timeout;
    config.smt_config.timeout_ms = config.smt_config.timeout_ms.min(args.timeout * 1000);
    config.calldata_size = args.calldata_size as usize;
    for selector in &args.function {
        let decoded = hex::decode(selector.trim_start_matches("0x"))
            .map_err(|_| "Function selectors must be four-byte hex values")?;
        config.function_selectors.push(
            decoded
                .try_into()
                .map_err(|_| "Function selectors must be exactly four bytes")?,
        );
    }
    for entry in &args.summary {
        let (target, kind) = parse_summary_entry(entry)?;
        config.explorer_config.summaries.register(target, kind);
    }
    Ok(())
}
fn parse_summary_entry(entry: &str) -> Result<(U256, InterfaceKind), String> {
    let (addr, kind) = entry
        .rsplit_once(':')
        .ok_or_else(|| format!("Summary '{entry}' must be ADDR:KIND"))?;
    let kind = match kind.trim().to_ascii_lowercase().as_str() {
        "erc20" | "erc-20" => InterfaceKind::Erc20,
        "erc721" | "erc-721" => InterfaceKind::Erc721,
        "chainlink" | "oracle" => InterfaceKind::ChainlinkOracle,
        "uniswap" | "uniswapv2" | "uniswap-v2" => InterfaceKind::UniswapV2Pair,
        other => {
            return Err(format!(
                "Unknown interface kind '{other}' (use erc20, erc721, chainlink, uniswap)"
            ))
        }
    };
    let bytes = hex::decode(addr.trim().trim_start_matches("0x"))
        .map_err(|_| format!("Summary address '{addr}' must be hex"))?;
    if bytes.is_empty() || bytes.len() > 32 {
        return Err(format!("Summary address '{addr}' must be 1..32 bytes"));
    }
    let mut word = [0u8; 32];
    word[32 - bytes.len()..].copy_from_slice(&bytes);
    Ok((U256::from_be_bytes(&word), kind))
}
fn emit_testgen(
    report: &AnalysisReport,
    bytecode: &[u8],
    config: &AnalysisConfig,
    output: &Path,
    format: OutputFormat,
) -> Result<i32, String> {
    let replays: Vec<WitnessReplay> = report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .filter(|v| !v.model.is_empty())
        .map(|v| {
            replay_witness_with_summaries(
                bytecode,
                v,
                config.calldata_size,
                config.gas_config.block_gas_limit,
                &config.explorer_config.summaries,
            )
        })
        .collect();
    let verified = replays.iter().filter(|r| r.verified()).count();
    match format {
        OutputFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(&json!({"verified":verified,"replays":replays}))
                .map_err(|e| e.to_string())?
        ),
        _ => {
            println!(
                "SymEx-EVM witness replay: {} modeled finding(s)",
                replays.len()
            );
            for replay in &replays {
                println!(
                    "[{:?}] {} at pc {}{}",
                    replay.status,
                    replay.finding,
                    replay.pc,
                    replay
                        .error
                        .as_ref()
                        .map(|e| format!(": {e}"))
                        .unwrap_or_default()
                );
            }
        }
    }
    if verified == 0 {
        println!("No verified witness; Foundry harness not written (inconclusive)");
        return Ok(2);
    }
    let harness = foundry::generate(bytecode, &replays)?;
    write_new(output, &harness)?;
    println!(
        "Wrote {} with {verified} verified witness(es)",
        output.display()
    );
    Ok(0)
}
fn emit_explain(
    report: &AnalysisReport,
    bytecode: &[u8],
    config: &AnalysisConfig,
    input: &Path,
    format: OutputFormat,
    gas_limit: Option<u64>,
) -> Result<i32, String> {
    use std::collections::BTreeMap;
    use symbolic_execution_core::disassemble;
    let replay_gas = gas_limit.unwrap_or_else(|| {
        config
            .gas_config
            .block_gas_limit
            .min(EXPLAIN_REPLAY_GAS_CAP)
    });
    let lines = disassemble(bytecode);
    let by_pc: BTreeMap<usize, _> = lines.iter().map(|line| (line.pc, line)).collect();
    let findings = &report.vulnerabilities.vulnerabilities;
    let replays: Vec<Option<WitnessReplay>> = findings
        .iter()
        .map(|v| {
            if v.model.is_empty() {
                None
            } else {
                Some(replay_witness_with_summaries(
                    bytecode,
                    v,
                    config.calldata_size,
                    replay_gas,
                    &config.explorer_config.summaries,
                ))
            }
        })
        .collect();
    match format {
        OutputFormat::Sarif => println!(
            "{}",
            serde_json::to_string_pretty(&sarif(report, input)).map_err(|e| e.to_string())?
        ),
        OutputFormat::Json => {
            let explained: Vec<Value> = findings
                .iter()
                .zip(&replays)
                .map(|(v, replay)| {
                    let path: Vec<Value> = v
                        .trace
                        .iter()
                        .filter_map(|pc| by_pc.get(pc))
                        .map(|line| json!({"pc": line.pc, "instruction": line.render()}))
                        .collect();
                    json!({"finding": v, "witness_path": path, "model": v.model, "replay": replay})
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "input": input.display().to_string(),
                    "verification": "inconclusive",
                    "replay_gas_budget": replay_gas,
                    "explained": explained,
                    "limitations": report.limitations
                }))
                .map_err(|e| e.to_string())?
            );
        }
        OutputFormat::Human => {
            println!("SymEx-EVM explain: {}", input.display());
            println!(
                "{} finding(s); verification remains inconclusive (no full safety proof)",
                findings.len()
            );
            println!("Replay gas budget: {replay_gas} (override with --gas-limit)");
            for (v, replay) in findings.iter().zip(&replays) {
                println!("\n[{}] {} at pc {}", v.severity, v.name, v.pc);
                if let Some(swc) = v.swc_id {
                    println!("  SWC-{swc}");
                }
                println!("  {}", v.description);
                if let Some(remediation) = &v.remediation {
                    println!("  Remediation: {remediation}");
                }
                println!("  Evidence: {}", v.evidence);
                if v.trace.is_empty() {
                    println!(
                        "  Witness path: none (loop-schema proof; replay reproduces gas exhaustion)"
                    );
                } else {
                    println!("  Witness path ({} steps):", v.trace.len());
                    for pc in &v.trace {
                        let marker = if *pc == v.pc { ">>" } else { "  " };
                        let text = by_pc
                            .get(pc)
                            .map(|line| line.render())
                            .unwrap_or_else(|| "<unaligned>".to_string());
                        println!("    {marker} pc {pc:>4}: {text}");
                    }
                }
                if v.model.is_empty() {
                    println!("  Model: none (structural finding; no solver valuation)");
                } else {
                    println!("  Model valuation:");
                    for entry in &v.model {
                        println!("    {} = {}", entry.variable, entry.value);
                    }
                }
                match replay {
                    Some(replay) => {
                        println!(
                            "  Replay: {:?}{}",
                            replay.status,
                            replay
                                .error
                                .as_ref()
                                .map(|e| format!(" ({e})"))
                                .unwrap_or_default()
                        );
                        for assumption in &replay.assumptions {
                            println!("    assumption: {assumption}");
                        }
                    }
                    None => println!("  Replay: not attempted (no model)"),
                }
            }
            println!("\nAssumptions and limitations:");
            for limitation in &report.limitations {
                println!("  - {limitation}");
            }
            println!("  - External calls are modeled opaquely; exploitability is not confirmed.");
            println!("  - Initial storage is zero; nonzero pre-state is unsupported.");
        }
    }
    Ok(0)
}
fn summary(report: &AnalysisReport, input: &Path) -> Value {
    json!({"input":input.display().to_string(),"bytecode_size":report.ir.bytecode.len(),"verification":"inconclusive",
        "exploration":{"paths":report.exploration.paths_explored,"states":report.exploration.states_visited,"infeasible_paths":report.exploration.infeasible_paths,"solver_queries":report.exploration.solver_queries,"incomplete":report.exploration.terminated_early},
        "function_selectors":report.ir.function_selectors.iter().map(hex::encode).collect::<Vec<_>>(),
        "findings":report.vulnerabilities.vulnerabilities,"detectors_run":report.vulnerabilities.detectors_run,
        "gas":report.gas_results.iter().map(|g|json!({"function":g.function_name,"observed_min":g.min_gas,"observed_max":g.max_gas,"has_unbounded_loop":g.has_unbounded_loop})).collect::<Vec<_>>(),
        "loops":report.loop_assessments,"witnesses":report.witnesses,"limitations":report.limitations})
}
fn sarif(report: &AnalysisReport, input: &Path) -> Value {
    let rules: std::collections::BTreeSet<_> = report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .map(|v| v.name.as_str())
        .collect();
    json!({"version":"2.1.0","runs":[{"tool":{"driver":{"name":"SymEx-EVM","version":symbolic_execution_core::VERSION,"rules":rules.iter().map(|id|json!({"id":id,"shortDescription":{"text":id}})).collect::<Vec<_>>()}},
        "results":report.vulnerabilities.vulnerabilities.iter().map(|v|json!({"ruleId":v.name,"level":if matches!(v.severity,symbolic_execution_core::vulnerabilities::Severity::Critical|symbolic_execution_core::vulnerabilities::Severity::High){"error"}else{"warning"},"message":{"text":format!("{}; {}",v.description,v.evidence)},
        "locations":[{"physicalLocation":{"artifactLocation":{"uri":input.file_name().unwrap_or_default().to_string_lossy()}},"logicalLocations":[{"name":format!("pc {}",v.pc),"kind":"instruction"}]}],"properties":{"programCounter":v.pc,"evidence":v.evidence}})).collect::<Vec<_>>(),
        "invocations":[{"executionSuccessful":true,"properties":{"verification":"inconclusive","limitations":report.limitations}}]}]})
}
fn write_new(path: &Path, contents: &str) -> Result<(), String> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
    file.write_all(contents.as_bytes())
        .map_err(|e| e.to_string())
}
fn load_bytecode(path: &Path) -> Result<Vec<u8>, String> {
    let data = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if matches!(extension, "bin" | "bytecode") {
        return Ok(data);
    }
    if let Ok(text) = std::str::from_utf8(&data) {
        let trimmed = text.trim();
        let normalized = trimmed.strip_prefix("0x").unwrap_or(trimmed);
        if extension == "hex"
            || (!normalized.is_empty()
                && normalized
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || c.is_ascii_whitespace()))
        {
            return hex::decode(normalized.split_whitespace().collect::<String>())
                .map_err(|e| format!("Invalid hex bytecode: {e}"));
        }
    }
    if extension == "hex" {
        return Err("Hex input must be UTF-8 text".into());
    }
    Ok(data)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn scratch_path(extension: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "symex-cli-{}-{}.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            extension
        ))
    }
    #[test]
    fn bytecode_loading_distinguishes_hex_and_binary() {
        for (extension, contents, expected) in [
            ("hex", b" 0x60 42\n00 ".as_slice(), vec![0x60, 0x42, 0]),
            ("bin", b"604200".as_slice(), b"604200".to_vec()),
            ("hex", b"".as_slice(), vec![]),
        ] {
            let path = scratch_path(extension);
            std::fs::write(&path, contents).unwrap();
            let result = load_bytecode(&path);
            std::fs::remove_file(&path).unwrap();
            assert_eq!(result.unwrap(), expected);
        }
    }
    #[test]
    fn malformed_hex_is_an_error() {
        for contents in [b"123".as_slice(), b"not hex".as_slice(), b"\xff".as_slice()] {
            let path = scratch_path("hex");
            std::fs::write(&path, contents).unwrap();
            let result = load_bytecode(&path);
            std::fs::remove_file(&path).unwrap();
            assert!(result.is_err());
        }
    }
    #[test]
    fn report_writes_do_not_overwrite_existing_files() {
        let path = scratch_path("sarif");
        write_new(&path, "original").unwrap();
        assert!(write_new(&path, "replacement").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn cli_rejects_invalid_resource_limits() {
        assert!(
            Cli::try_parse_from(["symex", "analyze", "-i", "x.hex", "--max-depth", "0"]).is_err()
        );
        assert!(Cli::try_parse_from([
            "symex",
            "analyze",
            "-i",
            "x.hex",
            "--calldata-size",
            "4097"
        ])
        .is_err());
        assert!(Cli::try_parse_from(["symex", "verify", "x.hex", "--profile", "unsafe"]).is_err());
        assert!(Cli::try_parse_from(["symex", "testgen", "-i", "x.hex"]).is_err());
        assert!(Cli::try_parse_from([
            "symex",
            "testgen",
            "-i",
            "x.hex",
            "-o",
            "out.sol",
            "--calldata-size",
            "8"
        ])
        .is_ok());
    }
    #[test]
    fn baseline_flags_require_a_path_and_parse() {
        assert!(Cli::try_parse_from(["symex", "verify", "x.hex", "--update-baseline"]).is_err());
        assert!(Cli::try_parse_from([
            "symex",
            "verify",
            "x.hex",
            "--baseline",
            "accepted.json",
            "--update-baseline"
        ])
        .is_ok());
        assert!(
            Cli::try_parse_from(["symex", "verify", "x.hex", "--baseline", "accepted.json"])
                .is_ok()
        );
    }
    #[test]
    fn explain_accepts_a_gas_limit_override() {
        assert!(Cli::try_parse_from(["symex", "explain", "-i", "x.hex"]).is_ok());
        assert!(
            Cli::try_parse_from(["symex", "explain", "-i", "x.hex", "--gas-limit", "10000"])
                .is_ok()
        );
        assert!(
            Cli::try_parse_from(["symex", "explain", "-i", "x.hex", "--gas-limit", "0"]).is_err()
        );
    }
    #[test]
    fn sarif_records_incomplete_verification() {
        let report = AnalysisEngine::new().analyze_bytecode(&[0]);
        let output = sarif(&report, Path::new("sample.hex"));
        assert_eq!(output["version"], "2.1.0");
        assert_eq!(
            output["runs"][0]["invocations"][0]["properties"]["verification"],
            "inconclusive"
        );
    }
    #[test]
    fn summary_entries_parse_addresses_and_kinds() {
        let (target, kind) = parse_summary_entry("0x1234:erc20").unwrap();
        assert_eq!(target, U256::from(0x1234u64));
        assert_eq!(kind, InterfaceKind::Erc20);
        assert_eq!(
            parse_summary_entry("2000:chainlink").unwrap().1,
            InterfaceKind::ChainlinkOracle
        );
        assert_eq!(
            parse_summary_entry("0xab:uniswap").unwrap().1,
            InterfaceKind::UniswapV2Pair
        );
        assert_eq!(
            parse_summary_entry("0xcd:erc721").unwrap().1,
            InterfaceKind::Erc721
        );
        assert!(parse_summary_entry("0x1234:bogus").is_err());
        assert!(parse_summary_entry("0x1234").is_err());
        assert!(parse_summary_entry("zz:erc20").is_err());
        assert!(Cli::try_parse_from([
            "symex",
            "analyze",
            "-i",
            "x.hex",
            "--summary",
            "0x1234:erc20"
        ])
        .is_ok());
    }
    #[test]
    fn u256_values_parse_decimal_and_hex() {
        assert_eq!(parse_u256("1000").unwrap(), U256::from(1000u64));
        assert_eq!(parse_u256("0x3e8").unwrap(), U256::from(1000u64));
        assert_eq!(parse_u256("0X3E8").unwrap(), U256::from(1000u64));
        assert_eq!(parse_u256("0").unwrap(), U256::ZERO);
        assert_eq!(
            parse_u256("0xffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff")
                .unwrap(),
            U256::MAX
        );
        assert!(parse_u256("").is_err());
        assert!(parse_u256("0xzz").is_err());
        assert!(parse_u256("12x").is_err());
        assert_eq!(fmt_u256(U256::from(415u64)), "0x19f");
        assert_eq!(fmt_u256(U256::ZERO), "0x0");
        assert!(Cli::try_parse_from([
            "symex",
            "flashloan",
            "--reserve0",
            "1000",
            "--reserve1",
            "1000",
            "--reference-price",
            "1",
            "--max-trade",
            "100000"
        ])
        .is_ok());
    }
}
