use std::path::PathBuf;
use std::process::ExitCode;

use grammarcraft_engine::dataset::{CorruptionConfig, parse_language_filter};
use grammarcraft_engine::gector_onnx::{
    GectorOnnxSpecialist, LoadedGectorArtifact, benchmark_latency_report,
    distill_and_quantize_report, train_calibrate_and_eval,
};

const MODEL_USAGE: &str = "\
grammarcraft-cli model — Phase 3 & Phase 4 local GECToR training, distillation, INT8 quantization, latency benchmark & inference

USAGE:
  grammarcraft-cli model train [--lang <pt-BR|en-US|all>] [--seed <N>] [--variants <N>] [--out <PATH>] [--format json|text]
  grammarcraft-cli model quantize [--lang <pt-BR|en-US|all>] [--seed <N>] [--variants <N>] [--max-features <N>] [--min-weight <F>] [--out <PATH>] [--format json|text]
  grammarcraft-cli model benchmark [--lang <pt-BR|en-US|all>] [--seed <N>] [--iterations <N>] [--budget-ms <F>] [--fp32] [--format json|text]
  grammarcraft-cli model infer (--model <PATH> | --onnx-dir <DIR>) --text <TEXT> [--lang <pt-BR|en-US>] [--keep-bias <F>] [--min-error-prob <F>] [--max-iterations <1..3>] [--format json|text]
  grammarcraft-cli model -h | --help
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Json,
    Text,
}

pub(crate) fn run(args: &[String]) -> Result<ExitCode, String> {
    let Some(sub) = args.first().map(String::as_str) else {
        print!("{MODEL_USAGE}");
        return Ok(ExitCode::SUCCESS);
    };
    match sub {
        "-h" | "--help" | "help" => {
            print!("{MODEL_USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        "train" => run_train(&args[1..]),
        "quantize" => run_quantize(&args[1..]),
        "benchmark" => run_benchmark(&args[1..]),
        "infer" => run_infer(&args[1..]),
        other => Err(format!(
            "unknown `model` subcommand `{other}`\n\n{MODEL_USAGE}"
        )),
    }
}

fn take_val<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("`{flag}` requires a value\n\n{MODEL_USAGE}"))
}

fn parse_format(raw: &str) -> Result<OutputFormat, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "json" => Ok(OutputFormat::Json),
        "text" => Ok(OutputFormat::Text),
        other => Err(format!(
            "unsupported `--format` `{other}` (expected `json` or `text`)"
        )),
    }
}

fn run_train(args: &[String]) -> Result<ExitCode, String> {
    let mut lang: Option<String> = None;
    let mut seed: Option<u64> = None;
    let mut variants: Option<usize> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut format = OutputFormat::Json;

    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{MODEL_USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--lang" => lang = Some(take_val(args, &mut i, "--lang")?.to_owned()),
            "--seed" => {
                let raw = take_val(args, &mut i, "--seed")?;
                seed = Some(
                    raw.parse::<u64>()
                        .map_err(|e| format!("invalid `--seed`: {e}"))?,
                );
            }
            "--variants" => {
                let raw = take_val(args, &mut i, "--variants")?;
                variants = Some(
                    raw.parse::<usize>()
                        .map_err(|e| format!("invalid `--variants`: {e}"))?,
                );
            }
            "--out" => out_path = Some(PathBuf::from(take_val(args, &mut i, "--out")?)),
            "--format" => format = parse_format(take_val(args, &mut i, "--format")?)?,
            other => return Err(format!("unknown `model train` option `{other}`")),
        }
        i += 1;
    }

    let filter = parse_language_filter(lang.as_deref()).map_err(|e| e.to_string())?;
    let defaults = CorruptionConfig::default();
    let (_tagger, artifact, report) = train_calibrate_and_eval(
        filter,
        seed.unwrap_or(defaults.seed),
        variants.unwrap_or(defaults.variants_per_sentence),
    );

    if let Some(dest) = out_path {
        artifact.save_atomic(&dest).map_err(|e| e.to_string())?;
    }

    match format {
        OutputFormat::Json => {
            let pretty = serde_json::to_string_pretty(&report)
                .map_err(|e| format!("failed formatting JSON: {e}"))?;
            println!("{pretty}");
        }
        OutputFormat::Text => {
            println!(
                "model_digest={} vocab={} keep_bias={:.2} min_error_prob={:.2} dev_f05={:.4} frozen_baseline_f05={:.4} frozen_hybrid_f05={:.4} delta_f05={:+.4}",
                report["model_digest"].as_str().unwrap_or(""),
                report["vocab_size"].as_u64().unwrap_or(0),
                report["calibration"]["keep_bias"].as_f64().unwrap_or(0.0),
                report["calibration"]["min_error_prob"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["calibration"]["dev_metrics"]["f05"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["frozen_evaluation"]["baseline_phase1"]["f05"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["frozen_evaluation"]["hybrid_phase3"]["f05"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["frozen_evaluation"]["delta_f05"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn run_quantize(args: &[String]) -> Result<ExitCode, String> {
    let mut lang: Option<String> = None;
    let mut seed: Option<u64> = None;
    let mut variants: Option<usize> = None;
    let mut max_features: usize = 640;
    let mut min_weight: f32 = 0.01;
    let mut out_path: Option<PathBuf> = None;
    let mut format = OutputFormat::Json;

    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{MODEL_USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--lang" => lang = Some(take_val(args, &mut i, "--lang")?.to_owned()),
            "--seed" => {
                let raw = take_val(args, &mut i, "--seed")?;
                seed = Some(
                    raw.parse::<u64>()
                        .map_err(|e| format!("invalid `--seed`: {e}"))?,
                );
            }
            "--variants" => {
                let raw = take_val(args, &mut i, "--variants")?;
                variants = Some(
                    raw.parse::<usize>()
                        .map_err(|e| format!("invalid `--variants`: {e}"))?,
                );
            }
            "--max-features" => {
                let raw = take_val(args, &mut i, "--max-features")?;
                max_features = raw
                    .parse::<usize>()
                    .map_err(|e| format!("invalid `--max-features`: {e}"))?;
            }
            "--min-weight" => {
                let raw = take_val(args, &mut i, "--min-weight")?;
                min_weight = raw
                    .parse::<f32>()
                    .map_err(|e| format!("invalid `--min-weight`: {e}"))?;
            }
            "--out" => out_path = Some(PathBuf::from(take_val(args, &mut i, "--out")?)),
            "--format" => format = parse_format(take_val(args, &mut i, "--format")?)?,
            other => return Err(format!("unknown `model quantize` option `{other}`")),
        }
        i += 1;
    }

    let filter = parse_language_filter(lang.as_deref()).map_err(|e| e.to_string())?;
    let defaults = CorruptionConfig::default();
    let (_tagger, artifact, report) = distill_and_quantize_report(
        filter,
        seed.unwrap_or(defaults.seed),
        variants.unwrap_or(defaults.variants_per_sentence),
        max_features,
        min_weight,
    );

    if let Some(dest) = out_path {
        artifact.save_atomic(&dest).map_err(|e| e.to_string())?;
    }

    match format {
        OutputFormat::Json => {
            let pretty = serde_json::to_string_pretty(&report)
                .map_err(|e| format!("failed formatting JSON: {e}"))?;
            println!("{pretty}");
        }
        OutputFormat::Text => {
            println!(
                "quantization={} digest={} fp32_bytes={} int8_bytes={} reduction_pct={:.2}% mem_reduction_pct={:.2}% frozen_fp32_f05={:.4} frozen_int8_f05={:.4}",
                report["quantization"].as_str().unwrap_or(""),
                report["model_digest"].as_str().unwrap_or(""),
                report["footprint"]["fp32_artifact_bytes"]
                    .as_u64()
                    .unwrap_or(0),
                report["footprint"]["int8_artifact_bytes"]
                    .as_u64()
                    .unwrap_or(0),
                report["footprint"]["artifact_size_reduction_pct"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["footprint"]["memory_reduction_pct"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["frozen_evaluation"]["hybrid_fp32"]["f05"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["frozen_evaluation"]["hybrid_int8"]["f05"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn run_benchmark(args: &[String]) -> Result<ExitCode, String> {
    let mut lang: Option<String> = None;
    let mut seed: Option<u64> = None;
    let mut iterations: usize = 60;
    let mut budget_ms: f64 = 300.0;
    let mut use_quantized = true;
    let mut format = OutputFormat::Json;

    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{MODEL_USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--lang" => lang = Some(take_val(args, &mut i, "--lang")?.to_owned()),
            "--seed" => {
                let raw = take_val(args, &mut i, "--seed")?;
                seed = Some(
                    raw.parse::<u64>()
                        .map_err(|e| format!("invalid `--seed`: {e}"))?,
                );
            }
            "--iterations" => {
                let raw = take_val(args, &mut i, "--iterations")?;
                iterations = raw
                    .parse::<usize>()
                    .map_err(|e| format!("invalid `--iterations`: {e}"))?;
            }
            "--budget-ms" => {
                let raw = take_val(args, &mut i, "--budget-ms")?;
                budget_ms = raw
                    .parse::<f64>()
                    .map_err(|e| format!("invalid `--budget-ms`: {e}"))?;
            }
            "--fp32" => use_quantized = false,
            "--format" => format = parse_format(take_val(args, &mut i, "--format")?)?,
            other => return Err(format!("unknown `model benchmark` option `{other}`")),
        }
        i += 1;
    }

    let filter = parse_language_filter(lang.as_deref()).map_err(|e| e.to_string())?;
    let defaults = CorruptionConfig::default();
    let report = benchmark_latency_report(
        filter,
        seed.unwrap_or(defaults.seed),
        iterations,
        budget_ms,
        use_quantized,
    );

    match format {
        OutputFormat::Json => {
            let pretty = serde_json::to_string_pretty(&report)
                .map_err(|e| format!("failed formatting JSON: {e}"))?;
            println!("{pretty}");
        }
        OutputFormat::Text => {
            println!(
                "mode={} budget_ms={:.1} within_budget={} cold_p50={:.3}ms cold_p95={:.3}ms warm_p95={:.3}ms goals_p95={:.3}ms model_ram={}B engine_ram={}B",
                report["precision_mode"].as_str().unwrap_or(""),
                report["budget_ms"].as_f64().unwrap_or(300.0),
                report["all_within_budget"].as_bool().unwrap_or(false),
                report["scenarios"]["cold_fast_only"]["p50_ms"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["scenarios"]["cold_fast_only"]["p95_ms"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["scenarios"]["warm_sentence_cache"]["p95_ms"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["scenarios"]["goals_change_gector_cache"]["p95_ms"]
                    .as_f64()
                    .unwrap_or(0.0),
                report["memory"]["model_memory_bytes"].as_u64().unwrap_or(0),
                report["memory"]["estimated_engine_memory_bytes"]
                    .as_u64()
                    .unwrap_or(0),
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn run_infer(args: &[String]) -> Result<ExitCode, String> {
    let mut model_path: Option<PathBuf> = None;
    let mut onnx_dir: Option<PathBuf> = None;
    let mut text: Option<String> = None;
    let mut lang = "pt-BR".to_owned();
    let mut keep_bias: Option<f32> = None;
    let mut min_error_prob: Option<f32> = None;
    let mut max_iterations: Option<usize> = None;
    let mut format = OutputFormat::Json;

    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{MODEL_USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--model" => model_path = Some(PathBuf::from(take_val(args, &mut i, "--model")?)),
            "--onnx-dir" => onnx_dir = Some(PathBuf::from(take_val(args, &mut i, "--onnx-dir")?)),
            "--text" => text = Some(take_val(args, &mut i, "--text")?.to_owned()),
            "--lang" => lang = take_val(args, &mut i, "--lang")?.to_owned(),
            "--keep-bias" => {
                let raw = take_val(args, &mut i, "--keep-bias")?;
                keep_bias = Some(
                    raw.parse::<f32>()
                        .map_err(|e| format!("invalid `--keep-bias`: {e}"))?,
                );
            }
            "--min-error-prob" => {
                let raw = take_val(args, &mut i, "--min-error-prob")?;
                min_error_prob = Some(
                    raw.parse::<f32>()
                        .map_err(|e| format!("invalid `--min-error-prob`: {e}"))?,
                );
            }
            "--max-iterations" => {
                let raw = take_val(args, &mut i, "--max-iterations")?;
                max_iterations = Some(
                    raw.parse::<usize>()
                        .map_err(|e| format!("invalid `--max-iterations`: {e}"))?,
                );
            }
            "--format" => format = parse_format(take_val(args, &mut i, "--format")?)?,
            other => return Err(format!("unknown `model infer` option `{other}`")),
        }
        i += 1;
    }

    let input = text.ok_or_else(|| "`model infer` requires `--text <TEXT>`".to_owned())?;
    let res = if let Some(dir) = onnx_dir {
        let specialist = GectorOnnxSpecialist::load_bundle_dir(&dir).map_err(|e| e.to_string())?;
        let mut cfg = specialist.calibration();
        if let Some(kb) = keep_bias {
            cfg.keep_bias = kb.clamp(-1.0, 1.0);
        }
        if let Some(mep) = min_error_prob {
            cfg.min_error_prob = mep.clamp(0.0, 1.0);
        }
        if let Some(iters) = max_iterations {
            cfg.max_iterations = iters.clamp(1, 3);
        }
        specialist
            .infer_to_json(&input, Some(cfg))
            .map_err(|e| e.to_string())?
    } else {
        let path = model_path.ok_or_else(|| {
            "`model infer` requires `--model <PATH>` or `--onnx-dir <DIR>`".to_owned()
        })?;
        let artifact = LoadedGectorArtifact::load_any(&path).map_err(|e| e.to_string())?;
        let mut cfg = artifact.calibration();
        if let Some(kb) = keep_bias {
            cfg.keep_bias = kb.clamp(-1.0, 1.0);
        }
        if let Some(mep) = min_error_prob {
            cfg.min_error_prob = mep.clamp(0.0, 1.0);
        }
        if let Some(iters) = max_iterations {
            cfg.max_iterations = iters.clamp(1, 3);
        }
        artifact
            .infer_to_json(&input, &lang, Some(cfg))
            .map_err(|e| e.to_string())?
    };
    match format {
        OutputFormat::Json => {
            let pretty = serde_json::to_string_pretty(&res)
                .map_err(|e| format!("failed formatting JSON: {e}"))?;
            println!("{pretty}");
        }
        OutputFormat::Text => {
            println!("{}", res["corrected"].as_str().unwrap_or(""));
        }
    }
    Ok(ExitCode::SUCCESS)
}
