#!/usr/bin/env python3
"""Runner oficial paralelo do benchmark padrão de 10.000 frases reais em PT-BR.

Executa `grammarcraft-cli api` em modo stdio NDJSON persistente com múltiplos workers
(zero cold-start por frase) para avaliar modelos ONNX e regras determinísticas em ~30-90s.
"""
from __future__ import annotations

import argparse
import collections
import concurrent.futures
import gzip
import json
import os
import pathlib
import statistics
import subprocess
import sys
import tempfile
import time
from typing import Any

DEFAULT_DATASET = pathlib.Path(__file__).resolve().parent / "pt_br_human_10k.jsonl.gz"
DEFAULT_CLI = pathlib.Path.home() / ".local/bin/grammarcraft-cli"
DEFAULT_ONNX_PT = pathlib.Path.home() / ".local/share/grammarcraft/models/active-pt-br"


def load_dataset(path: pathlib.Path, limit: int | None) -> list[dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    opener = gzip.open if path.suffix == ".gz" else open
    with opener(path, "rt", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            rows.append(json.loads(line))
            if limit is not None and len(rows) >= limit:
                break
    return rows


def apply_issues(text: str, issues: list[dict[str, Any]]) -> str:
    corrected = text
    # Aplica substituições top-1 não sobrepostas em ordem reversa de char_start
    last_start = len(text) + 1
    for iss in sorted(issues, key=lambda x: (x["char_start"], x["char_end"]), reverse=True):
        s, e = iss["char_start"], iss["char_end"]
        if e > last_start or s < 0 or e > len(corrected) or s > e:
            continue
        reps = iss.get("replacements") or []
        if not reps:
            continue
        rep = reps[0]["text"] if isinstance(reps[0], dict) else str(reps[0])
        corrected = corrected[:s] + rep + corrected[e:]
        last_start = s
    return corrected


def run_worker_shard(
    shard: list[dict[str, Any]],
    cli_path: str,
    onnx_pt_dir: str | None,
    lang: str,
    fast_only: bool,
    ignore_style: bool,
    single_thread_rten: bool = False,
) -> list[dict[str, Any]]:
    cmd = [cli_path, "api"]
    env = os.environ.copy()
    if single_thread_rten:
        # Avoid thread oversubscription and multi-process Rayon/rten contention across workers.
        env.setdefault("RTEN_NUM_THREADS", "1")
        env.setdefault("RAYON_NUM_THREADS", "1")
    tmp_xdg = None
    if onnx_pt_dir is None:
        # Isola XDG_DATA_HOME para impedir auto-descoberta de modelos ONNX
        tmp_xdg = tempfile.TemporaryDirectory(prefix="gc-bench-no-onnx-")
        env["XDG_DATA_HOME"] = tmp_xdg.name
    else:
        cmd.extend(["--onnx-pt-dir", onnx_pt_dir])

    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        bufsize=1,
        env=env,
    )
    assert proc.stdin is not None and proc.stdout is not None

    results: list[dict[str, Any]] = []
    try:
        # Warmup 1 frase para inicializar caches/rten antes de cronometrar
        warm_req = {
            "id": 0,
            "method": "v1.check",
            "params": {"text": "O projeto foi concluído ontem.", "lang": lang, "fast_only": fast_only},
        }
        proc.stdin.write(json.dumps(warm_req, ensure_ascii=False) + "\n")
        proc.stdin.flush()
        _ = proc.stdout.readline()

        for row in shard:
            req = {
                "id": row["id"],
                "method": "v1.check",
                "params": {
                    "text": row["source"],
                    "lang": lang,
                    "fast_only": fast_only,
                },
            }
            if ignore_style:
                req["params"]["categories"] = ["spelling_and_grammar"]
            t0 = time.perf_counter()
            proc.stdin.write(json.dumps(req, ensure_ascii=False) + "\n")
            proc.stdin.flush()
            line = proc.stdout.readline()
            dt_ms = (time.perf_counter() - t0) * 1000.0
            if not line:
                rc = proc.poll()
                if rc is None:
                    try:
                        rc = proc.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        rc = None
                err_txt = proc.stderr.read() if proc.stderr else ""
                raise RuntimeError(
                    f"grammarcraft-cli api exited unexpectedly (rc={rc}, id={row['id']}): {err_txt}"
                )
            reply = json.loads(line)
            if not reply.get("ok"):
                raise RuntimeError(f"api error on id={row['id']}: {reply.get('error')}")
            res = reply["result"]
            issues = res.get("issues", [])
            out_text = apply_issues(row["source"], issues)
            results.append(
                {
                    "id": row["id"],
                    "category": row["category"],
                    "source": row["source"],
                    "target": row["target"],
                    "edits": row["edits"],
                    "out": out_text,
                    "detected_lang": res.get("language", "?"),
                    "issues": [
                        {
                            "rule_id": i.get("rule_id", ""),
                            "excerpt": i.get("excerpt", ""),
                            "rep": (
                                i["replacements"][0]["text"]
                                if i.get("replacements") and isinstance(i["replacements"][0], dict)
                                else (i["replacements"][0] if i.get("replacements") else "")
                            ),
                        }
                        for i in issues
                    ],
                    "ms": dt_ms,
                }
            )
    finally:
        try:
            proc.stdin.close()
        except Exception:
            pass
        proc.wait(timeout=10)
        if tmp_xdg is not None:
            tmp_xdg.cleanup()
    return results


def score_row(row: dict[str, Any]) -> tuple[int, int, int, bool]:
    """Avalia (tp, fp, fn, exact) rigorosamente em nível de edição."""
    src = row["source"]
    tgt = row["target"]
    out = row["out"]
    edits = row["edits"]
    issues = row["issues"]

    if not edits:
        # Controle negativo (frase 100% correta): cada issue com mudança conta como FP
        fp = len([i for i in issues if i["rep"] and i["rep"] != i["excerpt"]])
        if fp == 0 and out != src:
            fp = 1
        return 0, fp, 0, (out == src)

    src_low = src.lower()
    out_low = out.lower()
    tp = 0
    fn = 0
    expected_wrongs = set()
    for ed in edits:
        wrong = ed["wrong"].lower()
        right = ed["right"].lower()
        expected_wrongs.add(wrong)
        if right in out_low and (
            out_low.count(right) > src_low.count(right)
            or out_low.count(wrong) < src_low.count(wrong)
        ):
            tp += 1
        else:
            fn += 1

    # Edições extras em trechos que NÃO eram erro esperado contam como FP!
    fp = 0
    for iss in issues:
        ex = iss["excerpt"].lower().strip()
        rep = iss["rep"].lower().strip()
        if not rep or rep == ex:
            continue
        if not any(w == ex or ex in w or w in ex for w in expected_wrongs):
            fp += 1

    exact = out == tgt
    return tp, fp, fn, exact


def compute_prf(tp: int, fp: int, fn: int) -> tuple[float, float, float]:
    p = tp / (tp + fp) if (tp + fp) > 0 else 1.0
    r = tp / (tp + fn) if (tp + fn) > 0 else 0.0
    f05 = (1.25 * p * r) / (0.25 * p + r) if (0.25 * p + r) > 0 else 0.0
    return p, r, f05


def main() -> int:
    parser = argparse.ArgumentParser(description="Standard 10,000-sentence PT-BR human benchmark runner")
    parser.add_argument("--dataset", type=pathlib.Path, default=DEFAULT_DATASET)
    parser.add_argument("--cli", type=pathlib.Path, default=DEFAULT_CLI)
    parser.add_argument(
        "--onnx-pt-dir",
        type=str,
        default=str(DEFAULT_ONNX_PT),
        help="Path to PT-BR ONNX bundle dir, or 'none' for rules+SymSpell only",
    )
    parser.add_argument("--lang", type=str, default="pt-BR", help="'pt-BR' (default) or 'auto'")
    parser.add_argument("--fast-only", action="store_true", help="Benchmark critical-path fast_only mode")
    parser.add_argument(
        "--spelling-grammar-only",
        action="store_true",
        default=True,
        help="Evaluate spelling_and_grammar category (default: true; excludes subjective style suggestions)",
    )
    parser.add_argument(
        "--include-style",
        action="store_true",
        help="Include style/clarity suggestions when scoring",
    )
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--limit", type=int, default=None)
    parser.add_argument("--label", type=str, default=None)
    parser.add_argument("--json-out", type=pathlib.Path, default=None)
    args = parser.parse_args()

    if not args.dataset.exists():
        print(f"error: dataset not found at {args.dataset}", file=sys.stderr)
        return 1
    if not args.cli.exists():
        print(f"error: grammarcraft-cli not found at {args.cli}", file=sys.stderr)
        return 1

    onnx_dir = None if args.onnx_pt_dir.lower() in ("none", "", "off") else args.onnx_pt_dir
    if onnx_dir is not None and not pathlib.Path(onnx_dir).exists():
        print(f"error: ONNX dir not found at {onnx_dir}", file=sys.stderr)
        return 1

    rows = load_dataset(args.dataset, args.limit)
    ignore_style = not args.include_style
    workers = max(1, min(args.workers, len(rows)))
    label = args.label or (
        "Rules+SymSpell only"
        if onnx_dir is None
        else f"Full ({pathlib.Path(onnx_dir).resolve().name})"
    )

    print(
        f"[bench] Running `{label}` on {len(rows):,} sentences "
        f"(workers={workers}, lang={args.lang}, fast_only={args.fast_only}, "
        f"spelling_grammar_only={ignore_style})...",
        flush=True,
    )

    shards = [rows[i::workers] for i in range(workers)]
    wall_t0 = time.perf_counter()
    all_res: list[dict[str, Any]] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as ex:
        futs = [
            ex.submit(
                run_worker_shard,
                shard,
                str(args.cli),
                onnx_dir,
                args.lang,
                args.fast_only,
                ignore_style,
                workers > 1,
            )
            for shard in shards
            if shard
        ]
        for fut in concurrent.futures.as_completed(futs):
            all_res.extend(fut.result())
    wall_s = time.perf_counter() - wall_t0
    all_res.sort(key=lambda r: r["id"])

    total_tp = total_fp = total_fn = 0
    exact_err = total_err_rows = 0
    clean_rows = clean_fp_rows = 0
    lang_wrong = 0
    by_cat: dict[str, dict[str, int]] = {}
    fp_by_rule: collections.Counter[str] = collections.Counter()
    fp_examples: dict[str, list[str]] = collections.defaultdict(list)
    fn_examples: dict[str, list[str]] = collections.defaultdict(list)
    latencies = [r["ms"] for r in all_res]

    for r in all_res:
        cat = r["category"]
        if cat not in by_cat:
            by_cat[cat] = {"rows": 0, "tp": 0, "fp": 0, "fn": 0, "exact": 0, "fp_rows": 0}
        c = by_cat[cat]
        c["rows"] += 1
        if r["detected_lang"] != "pt-BR":
            lang_wrong += 1

        tp, fp, fn, exact = score_row(r)
        total_tp += tp
        total_fp += fp
        total_fn += fn
        c["tp"] += tp
        c["fp"] += fp
        c["fn"] += fn
        if exact:
            c["exact"] += 1
        if fp > 0:
            c["fp_rows"] += 1

        if r["edits"]:
            total_err_rows += 1
            if exact:
                exact_err += 1
            if fn > 0 and len(fn_examples[cat]) < 3:
                fn_examples[cat].append(f"SRC: {r['source']} | OUT: {r['out']} | TGT: {r['target']}")
        else:
            clean_rows += 1
            if fp > 0:
                clean_fp_rows += 1
                for iss in r["issues"]:
                    if iss["rep"] and iss["rep"] != iss["excerpt"]:
                        key = iss["rule_id"]
                        fp_by_rule[key] += 1
                        if len(fp_examples[key]) < 5:
                            fp_examples[key].append(f"'{iss['excerpt']}'->'{iss['rep']}' in: {r['source'][:80]}")

    p, rec, f05 = compute_prf(total_tp, total_fp, total_fn)
    lats_sorted = sorted(latencies)
    p50 = statistics.median(lats_sorted)
    p95 = lats_sorted[min(len(lats_sorted) - 1, int(len(lats_sorted) * 0.95))]
    p99 = lats_sorted[min(len(lats_sorted) - 1, int(len(lats_sorted) * 0.99))]
    throughput = len(all_res) / max(wall_s, 1e-6)
    clean_fp_rate = (clean_fp_rows / clean_rows * 100.0) if clean_rows else 0.0

    print("\n" + "=" * 92)
    print(f"BENCHMARK RESULT: {label} ({len(all_res):,} sentences in {wall_s:.1f}s | {throughput:.1f} sent/s)")
    print("=" * 92)
    print(
        f"Overall Edit Metrics : TP={total_tp:,}  FP={total_fp:,}  FN={total_fn:,}  |  "
        f"Precision={p*100:.2f}%  Recall={rec*100:.2f}%  F0.5={f05:.4f}"
    )
    print(
        f"Sentence Exact Match : {exact_err:,}/{total_err_rows:,} ({exact_err/max(total_err_rows,1)*100:.2f}%)  |  "
        f"Clean Control FP: {clean_fp_rows:,}/{clean_rows:,} ({clean_fp_rate:.2f}%)"
    )
    print(
        f"Latency (per sent)   : p50={p50:.1f}ms  p95={p95:.1f}ms  p99={p99:.1f}ms  |  "
        f"Non-pt-BR detected: {lang_wrong:,}"
    )

    print("\nBreakdown by Category:")
    print(f"  {'Category':20s} | {'Rows':>5s} | {'TP':>5s} | {'FP':>5s} | {'FN':>5s} | {'Prec':>7s} | {'Rec':>7s} | {'F0.5':>6s} | {'Exact/CleanOK':>13s}")
    print("  " + "-" * 88)
    cat_summary: dict[str, Any] = {}
    for cat in [
        "whatsapp_accent",
        "crase",
        "paronyms",
        "agreement",
        "pronouns_regency",
        "qwerty_typos",
        "spelling_hard",
        "multi_error",
        "clean_control",
    ]:
        if cat not in by_cat:
            continue
        c = by_cat[cat]
        cp, cr, cf = compute_prf(c["tp"], c["fp"], c["fn"])
        exact_pct = c["exact"] / max(c["rows"], 1) * 100.0
        cat_summary[cat] = {
            **c,
            "precision": round(cp, 4),
            "recall": round(cr, 4),
            "f05": round(cf, 4),
            "exact_rate": round(exact_pct, 2),
        }
        if cat == "clean_control":
            print(
                f"  {cat:20s} | {c['rows']:5d} | {'-':>5s} | {c['fp']:5d} | {'-':>5s} | "
                f"{'-':>7s} | {'-':>7s} | {'-':>6s} | {c['exact']:5d}/{c['rows']:<5d} ({exact_pct:5.1f}%)"
            )
        else:
            print(
                f"  {cat:20s} | {c['rows']:5d} | {c['tp']:5d} | {c['fp']:5d} | {c['fn']:5d} | "
                f"{cp*100:6.2f}% | {cr*100:6.2f}% | {cf:6.4f} | {c['exact']:5d}/{c['rows']:<5d} ({exact_pct:5.1f}%)"
            )

    if fp_by_rule:
        print("\nTop False Positive Sources on clean_control:")
        for rule_id, cnt in fp_by_rule.most_common(10):
            print(f"  {cnt:4d}x  {rule_id}")
            for ex in fp_examples[rule_id][:3]:
                print(f"         - {ex}")

    if args.json_out is not None:
        report = {
            "label": label,
            "dataset": str(args.dataset.name),
            "sentences": len(all_res),
            "wall_seconds": round(wall_s, 2),
            "throughput_sent_per_sec": round(throughput, 2),
            "lang_mode": args.lang,
            "fast_only": args.fast_only,
            "spelling_grammar_only": ignore_style,
            "onnx_pt_dir": onnx_dir,
            "overall": {
                "tp": total_tp,
                "fp": total_fp,
                "fn": total_fn,
                "precision": round(p, 4),
                "recall": round(rec, 4),
                "f05": round(f05, 4),
                "exact_match_errors": exact_err,
                "error_sentences": total_err_rows,
                "exact_match_rate": round(exact_err / max(total_err_rows, 1), 4),
                "clean_fp_sentences": clean_fp_rows,
                "clean_sentences": clean_rows,
                "clean_fp_rate": round(clean_fp_rows / max(clean_rows, 1), 4),
                "latency_ms": {"p50": round(p50, 2), "p95": round(p95, 2), "p99": round(p99, 2)},
                "non_pt_br_detected": lang_wrong,
            },
            "categories": cat_summary,
            "top_clean_fp_rules": dict(fp_by_rule.most_common(15)),
        }
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        print(f"\n[bench] Saved JSON report to {args.json_out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
