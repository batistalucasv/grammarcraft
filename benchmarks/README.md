# GrammarCraft Standard PT-BR Human Writing Benchmark (`pt-br-10k-v1`)

This directory hosts the frozen **10,000-sentence PT-BR real human writing benchmark** used as the default regression and model-comparison suite for GrammarCraft.

## Dataset (`pt_br_human_10k.jsonl.gz`)

- **Size:** `10,000` sentences (`7,000` with `7,500` realistic human errors + `3,000` untouched clean sentences for strict false-positive measurement), `456.6 KiB` compressed.
- **SHA-256:** `9162eacd9a6f3e90b9901d091218e8a10697c5ce7f44c22150e76194563f5c59`
- **Source & License:** Hold-out Portuguese sentences written by humans from [Tatoeba](https://tatoeba.org/) (`por_sentences.tsv.bz2`, **CC-BY-2.0**).
- **Zero Train Leakage:** `build_ptbr_human_10k.py` skips the first `150,000` valid Tatoeba sentences (well past the `--tatoeba-target 75000` slice used during v3/v4 training) before sampling deterministically with `seed=20261202`.

### Category Breakdown

| Category | Sentences | Description |
| :--- | :---: | :--- |
| `whatsapp_accent` | `1,250` | Everyday omitted accents (`nao`, `tambem`, `voce`, `amanha`, `reuniao`, `relatorio`) & colloquial merges (`oque`, `agente`, `porfavor`) |
| `crase` | `1,000` | Real omitted crase (`à`/`às` → `a`/`as`) and spurious crase before infinitives/masculine expressions (`à trabalhar`, `à partir`) |
| `paronyms` | `1,000` | `mas`/`mais`, `a`/`há`, `traz`/`trás`, `mal`/`mau`, `a fim`/`afim`, `tem`/`têm`, `por que`/`porque` |
| `agreement` | `1,000` | Verbal & nominal agreement (`nós vai`, `eles foi`, `os aluno`, `fazem dois anos`, `houveram problemas`) |
| `pronouns_regency` | `750` | `para mim + infinitivo`, `a gente fomos`, `meia cansada`, `entre eu e`, `concerteza`/`apartir`/`derrepente` |
| `qwerty_typos` | `1,000` | Realistic interior adjacent-letter transpositions on real PT-BR words (`>= 6` chars) |
| `spelling_hard` | `500` | Classic PT-BR spelling traps (`excessão`, `analizar`, `paralizar`, `beneficiente`, `impecilho`, `reinvindicar`, `n` before `p`/`b`, etc.) |
| `multi_error` | `500` | 2–3 combined error types in the same sentence |
| `clean_control` | `3,000` | Untouched valid PT-BR sentences (50% with tricky constructions like `à`, `há`, `mal`, `para mim`, `meia`, proper nouns) |

## How to Run

```bash
# Default: evaluates active-pt-br ONNX specialist + deterministic rules + PT-BR SymSpell (8 workers)
python3 benchmarks/run_ptbr_10k.py --workers 8

# Rules + SymSpell baseline (no ONNX model)
python3 benchmarks/run_ptbr_10k.py --onnx-pt-dir none --workers 8

# Compare a specific ONNX bundle (e.g., v1, v4, v5-fast-6l, or v5-distill)
python3 benchmarks/run_ptbr_10k.py \
  --onnx-pt-dir ~/.local/share/grammarcraft/models/active-pt-br \
  --workers 8 \
  --json-out /tmp/bench_report.json

# Also test auto language detection end-to-end
python3 benchmarks/run_ptbr_10k.py --lang auto --workers 8
```

> **Note:** When `--workers > 1`, `run_ptbr_10k.py` defaults `RTEN_NUM_THREADS=1` and `RAYON_NUM_THREADS=1` per worker process (unless already set in the environment) to prevent CPU oversubscription and multi-process threadpool contention across parallel workers.

## Official Baseline Leaderboard (`pt-br-10k-v1`, 10,000 sentences, `lang=pt-BR`, `spelling_and_grammar`)

| System | TP (/7,500) | FP Total | Precision | Recall | **F0.5** | Exact Match (/7,000) | Clean Control FP (/3,000) | Latency `p50` / `p95` | Wall Time (8w) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **Rules + SymSpell** *(no ONNX, baseline)* | `4,421` | `848` | `83.91%` | `58.95%` | `0.7736` | `51.84%` | `262` (`8.73%`) | `0.2 ms` / `23.4 ms` | `6.4 s` |
| **PT-BR v1 (6L) + Rules** *(baseline)* | `5,730` | `1,500` | `79.25%` | `76.40%` | `0.7867` | `64.50%` | `494` (`16.47%`) | `51.0 ms` / `96.9 ms` | `71.9 s` |
| **PT-BR v4-distill (12L) + Rules** *(baseline)* | `6,537` | `925` | `87.60%` | `87.16%` | `0.8751` | `79.56%` | `303` (`10.10%`) | `104.1 ms` / `158.5 ms` | `139.1 s` |
| **Rules + SymSpell (Wave 1, `1713a94`)** *(no ONNX)* | `4,554` | **`190`** | **`95.99%`** | `60.72%` | `0.8600` | `57.04%` (`3,993/7,000`) | **`56` (`1.87%`)** | `0.2 ms` / `28.8 ms` | `7.8 s` |
| **PT-BR v4-distill (12L) + Rules (Wave 1, `1713a94`)** | `6,671` | `295` | `95.77%` | `88.95%` | `0.9432` | `85.60%` (`5,992/7,000`) | `101` (`3.37%`) | `166.6 ms` / `271.9 ms` | `204.9 s` |
| **PT-BR v5-fast-6l (6L) + Rules (`208fa02`, 1t/w)** | `6,663` | `311` | `95.54%` | `88.84%` | `0.9412` | `85.11%` (`5,958/7,000`) | `102` (`3.40%`) | `94.2 ms` / `173.5 ms` | `122.4 s` |
| **PT-BR v5-distill (12L) + Rules (`208fa02`, 1t/w)** | **`6,696`** | `284` | `95.93%` | **`89.28%`** | **`0.9452`** | **`85.81%` (`6,007/7,000`)** | `90` (`3.00%`) | `152.5 ms` / `262.7 ms` | `643.5 s` |

### Category F0.5 Progression (`Rules` → `v1` → `v4-distill` → `v5-fast-6l` → `v5-distill`)

| Category | Rules + SymSpell | PT-BR v1 (6L) + Rules | PT-BR v4-distill + Wave 1 (`1713a94`) | PT-BR v5-fast-6l (6L) (`208fa02`) | **PT-BR v5-distill (12L) (`208fa02`)** |
| :--- | :---: | :---: | :---: | :---: | :---: |
| `whatsapp_accent` | `0.9243` | `0.8917` | `0.9738` (`96.3%` R) | `0.9743` (`96.6%` R) | **`0.9754`** (`96.5%` R) |
| `crase` | `0.0147` | `0.8557` | **`0.9466`** (`90.8%` R) | `0.9338` (`88.3%` R) | `0.9463` (**`91.0%`** R) |
| `paronyms` | `0.8346` | `0.8944` | **`0.9682`** (`94.5%` R) | `0.9655` (`94.0%` R) | `0.9667` (`94.2%` R) |
| `agreement` | `0.3559` | `0.4973` | `0.9663` (`96.4%` R) | `0.9713` (`96.2%` R) | **`0.9732`** (`96.7%` R) |
| `pronouns_regency` | `0.7377` | `0.6885` | `0.8285` (`53.9%` R) | `0.8231` (`53.9%` R) | **`0.8292`** (`54.0%` R) |
| `qwerty_typos` | `0.8703` | `0.8406` | **`0.9607`** (`91.0%` R) | `0.9561` (`91.1%` R) | `0.9585` (`91.1%` R) |
| `spelling_hard` | `0.9134` | `0.8846` | `0.9459` (`84.0%` R) | **`0.9506`** (`87.0%` R) | `0.9490` (`87.0%` R) |
| `multi_error` | `0.9375` | `0.9314` | `0.9753` (`91.6%` R) | **`0.9756`** (`92.1%` R) | `0.9754` (`92.0%` R) |
| `clean_control` (OK rate) | `91.3%` | `83.5%` | `96.6%` OK (`101/3,000` FP) | `96.6%` OK (`102/3,000` FP) | **`97.0%` OK** *(`90/3,000` FP = `3.00%`; only `36` from ONNX = `1.20%`!)* |

## Rebuilding the Dataset

```bash
python3 benchmarks/build_ptbr_human_10k.py
```
