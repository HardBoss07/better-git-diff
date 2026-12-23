#!/usr/bin/env python3
import argparse
import html
import json
import math
import os
import shutil
import stat
import subprocess
import sys
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Callable, Optional

os.environ["TOKENIZERS_PARALLELISM"] = "false"
os.environ["HF_HUB_DISABLE_PROGRESS_BARS"] = "1"
os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
os.environ["HF_HUB_VERBOSITY"] = "error"
os.environ["TRANSFORMERS_VERBOSITY"] = "error"
os.environ["TRANSFORMERS_NO_ADVISORY_WARNINGS"] = "1"

import tiktoken
from transformers import AutoTokenizer


@dataclass
class TokenizerSpec:
    short_name: str
    display_name: str
    count_fn: Callable[[str], int]


@dataclass
class VariantResult:
    label: str
    note: str
    lines: int
    chars: int
    tokens: dict[str, int]


def find_repo_root() -> Path:
    for start in (Path.cwd(), Path(__file__).resolve().parent):
        for candidate in (start, *start.parents):
            if (candidate / "Cargo.toml").is_file():
                return candidate
    return Path.cwd()


def build_binary(repo_root: Path, release: bool) -> Path:
    cmd = ["cargo", "build", "-q"]
    if release:
        cmd.append("--release")

    res = subprocess.run(
        cmd,
        cwd=repo_root,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if res.returncode != 0:
        sys.exit(f"Cargo build failed:\n{res.stderr.strip()}")

    profile = "release" if release else "debug"
    suffix = ".exe" if os.name == "nt" else ""
    bin_path = repo_root / "target" / profile / f"better-git-diff{suffix}"
    if not bin_path.is_file():
        sys.exit(f"Built binary not found at {bin_path}")
    return bin_path


def run_cmd(cmd: list[str], cwd: Path, allow_exit_1: bool = False) -> str:
    res = subprocess.run(
        cmd,
        cwd=cwd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if res.returncode != 0 and not (allow_exit_1 and res.returncode == 1):
        sys.exit(f"Command failed ({' '.join(cmd)}):\n{res.stderr.strip()}")
    return res.stdout


def format_delta(baseline: int, optimized: int) -> str:
    if baseline == 0:
        return "0.0% (0)"
    saved = baseline - optimized
    pct = (saved / baseline) * 100.0
    if saved >= 0:
        return f"-{pct:.1f}% (-{saved:,})"
    return f"+{abs(pct):.1f}% (+{abs(saved):,})"


def load_hf_tokenizer(candidates: list[str]):
    for repo_id in candidates:
        for local_only in (True, False):
            try:
                return AutoTokenizer.from_pretrained(
                    repo_id,
                    trust_remote_code=False,
                    local_files_only=local_only,
                )
            except Exception:
                continue
    return None


def count_anthropic_api(text: str, api_key: str) -> Optional[int]:
    req = urllib.request.Request(
        "https://api.anthropic.com/v1/messages/count_tokens",
        data=json.dumps({
            "model": "claude-sonnet-4-6",
            "messages": [{"role": "user", "content": text}],
        }).encode("utf-8"),
        headers={
            "x-api-key": api_key,
            "anthropic-version": "2023-06-01",
            "content-type": "application/json",
        },
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            return json.loads(resp.read().decode("utf-8")).get("input_tokens")
    except Exception:
        return None


def count_gemini_api(text: str, api_key: str) -> Optional[int]:
    url = (
        "https://generativelanguage.googleapis.com/v1beta/models/"
        f"gemini-2.5-flash:countTokens?key={api_key}"
    )
    req = urllib.request.Request(
        url,
        data=json.dumps({"contents": [{"parts": [{"text": text}]}]}).encode("utf-8"),
        headers={"content-type": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            return json.loads(resp.read().decode("utf-8")).get("totalTokens")
    except Exception:
        return None


def load_tokenizers() -> list[TokenizerSpec]:
    specs: list[TokenizerSpec] = []

    o200k = tiktoken.get_encoding("o200k_base")
    specs.append(TokenizerSpec(
        short_name="o200k_base",
        display_name="GPT-6.1 Sol / Astra / Luna (`o200k_base`)",
        count_fn=lambda t: len(o200k.encode_ordinary(t)),
    ))

    cl100k = tiktoken.get_encoding("cl100k_base")
    specs.append(TokenizerSpec(
        short_name="cl100k_base",
        display_name="GPT-4 / 3.5 (`cl100k_base`)",
        count_fn=lambda t: len(cl100k.encode_ordinary(t)),
    ))

    hf_specs = [
        (
            "DeepSeek",
            "DeepSeek V4.1 Flash / V4 Pro",
            ["deepseek-ai/DeepSeek-V4.1-Flash", "deepseek-ai/DeepSeek-V3"],
        ),
        (
            "Qwen",
            "Qwen 3 / 3.8",
            ["Qwen/Qwen3-0.6B", "Qwen/Qwen2.5-7B-Instruct"],
        ),
        (
            "Mistral",
            "Mistral Large 4",
            ["mistralai/Mistral-Large-4-1T-A52B", "mistralai/Mistral-7B-Instruct-v0.3"],
        ),
    ]

    for short_name, display_name, candidates in hf_specs:
        tok = load_hf_tokenizer(candidates)
        if tok is not None:
            specs.append(TokenizerSpec(
                short_name=short_name,
                display_name=display_name,
                count_fn=lambda t, _tok=tok: len(_tok.encode(t, add_special_tokens=False)),
            ))

    gemini_key = os.environ.get("GEMINI_API_KEY", "").strip()
    if gemini_key:
        specs.append(TokenizerSpec(
            short_name="Gemini",
            display_name="Gemini 3.8 Flash / 3.1 Pro",
            count_fn=lambda t: count_gemini_api(t, gemini_key) or math.ceil(len(t) / 3.8),
        ))
    else:
        gemma_tok = load_hf_tokenizer(["unsloth/gemma-3-1b-it"])
        if gemma_tok is not None:
            specs.append(TokenizerSpec(
                short_name="Gemini (proxy)",
                display_name="Gemini 3.8 Flash / 3.1 Pro *(proxy)*",
                count_fn=lambda t, _tok=gemma_tok: len(_tok.encode(t, add_special_tokens=False)),
            ))

    anthropic_key = os.environ.get("ANTHROPIC_API_KEY", "").strip()
    if anthropic_key:
        specs.append(TokenizerSpec(
            short_name="Claude",
            display_name="Claude Fable 5.1 / Opus 5.5 / Sonnet 5.5",
            count_fn=lambda t: count_anthropic_api(t, anthropic_key) or math.ceil(len(t) / 3.5),
        ))
    else:
        specs.append(TokenizerSpec(
            short_name="Claude (proxy)",
            display_name="Claude Fable 5.1 / Opus 5.5 / Sonnet 5.5 *(proxy)*",
            count_fn=lambda t: math.ceil(len(t) / 3.5),
        ))

    return specs


def write_file(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8", newline="\n")


def init_repo(repo_dir: Path) -> None:
    if repo_dir.exists():
        shutil.rmtree(repo_dir, ignore_errors=True)
    repo_dir.mkdir(parents=True, exist_ok=True)
    run_cmd(["git", "init", "-q"], cwd=repo_dir)
    run_cmd(["git", "config", "user.name", "Benchmark Bot"], cwd=repo_dir)
    run_cmd(["git", "config", "user.email", "bench@example.com"], cwd=repo_dir)


def generate_rust_module(prefix: str, count: int, version: int) -> str:
    lines = [
        f"pub struct {prefix}Context {{",
        "    pub timeout_ms: u64,",
        "    pub retries: u8,",
        "    pub strict: bool,",
        "}",
        "",
    ]
    for i in range(1, count + 1):
        if version == 1:
            lines.extend([
                f"pub fn {prefix.lower()}_handler_{i}(raw: &str, ctx: &{prefix}Context) -> Result<String, String> {{",
                "    if raw.trim().is_empty() {",
                f"        return Err(\"empty payload for {i}\".to_string());",
                "    }",
                "    let mut out = String::new();",
                "    for line in raw.lines() {",
                "        let trimmed = line.trim();",
                "        if !trimmed.is_empty() && !trimmed.starts_with('#') {",
                "            out.push_str(trimmed);",
                "            out.push('\\n');",
                "        }",
                "    }",
                "    if ctx.strict && out.is_empty() {",
                f"        return Err(\"no valid lines for {i}\".to_string());",
                "    }",
                "    Ok(out)",
                "}",
                "",
            ])
        else:
            lines.extend([
                f"pub fn {prefix.lower()}_handler_{i}(raw: &str, ctx: &{prefix}Context) -> Result<String, AppError> {{",
                "    let trimmed_all = raw.trim();",
                "    if trimmed_all.is_empty() {",
                f"        return Err(AppError::EmptyPayload({i}));",
                "    }",
                "    let mut out = String::with_capacity(trimmed_all.len());",
                "    for line in trimmed_all.lines().map(str::trim) {",
                "        if !line.is_empty() && !line.starts_with('#') {",
                "            out.push_str(line);",
                "            out.push('\\n');",
                "        }",
                "    }",
                "    if ctx.strict && out.is_empty() {",
                f"        return Err(AppError::NoValidLines({i}));",
                "    }",
                "    Ok(out)",
                "}",
                "",
            ])
    return "\n".join(lines)


def generate_ts_service(count: int, version: int) -> str:
    lines = [
        "export interface ApiResponse<T> {",
        "    data: T;",
        "    status: number;",
        "    requestId: string;",
        "}",
        "",
    ]
    for i in range(1, count + 1):
        if version == 1:
            lines.extend([
                f"export async function fetchResource{i}(endpoint: string): Promise<ApiResponse<unknown>> {{",
                "    const res = await fetch(endpoint);",
                "    if (!res.ok) {",
                f"        throw new Error(`Request {i} failed: ${{res.status}}`);",
                "    }",
                "    const data = await res.json();",
                "    return { data, status: res.status, requestId: res.headers.get('x-req-id') ?? '' };",
                "}",
                "",
            ])
        else:
            lines.extend([
                f"export async function fetchResource{i}(endpoint: string, signal?: AbortSignal): Promise<ApiResponse<unknown>> {{",
                "    const res = await fetch(endpoint, { signal, headers: { 'accept': 'application/json' } });",
                "    if (!res.ok) {",
                f"        throw new HttpError(res.status, `Request {i} failed`);",
                "    }",
                "    const data = await res.json();",
                "    return { data, status: res.status, requestId: res.headers.get('x-request-id') ?? 'unknown' };",
                "}",
                "",
            ])
    return "\n".join(lines)


def setup_refactor_repo(repo_dir: Path) -> None:
    init_repo(repo_dir)

    write_file(repo_dir / "src/parser.rs", generate_rust_module("Parser", 14, 1))
    write_file(repo_dir / "src/engine.rs", generate_rust_module("Engine", 10, 1))
    write_file(repo_dir / "src/service.ts", generate_ts_service(10, 1))

    legacy_auth = "\n".join(
        [
            f"pub fn legacy_verify_{i}(token: &str, secret: &str) -> bool {{\n"
            f"    if token.len() < {i % 12 + 4} || secret.is_empty() {{\n"
            f"        return false;\n"
            f"    }}\n"
            f"    token.starts_with(secret)\n"
            f"}}\n"
            for i in range(1, 37)
        ]
    )
    old_docs = "\n".join(
        [f"- Legacy step {i}: migrate caller from v1 auth middleware to v2 JWT guard." for i in range(1, 101)]
    ) + "\n"
    lockfile_v1 = "\n".join(
        [
            f"[[package]]\nname = \"crate-{i}\"\nversion = \"1.0.{i}\"\n"
            f"source = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
            f"checksum = \"{'a' * 64}\"\n"
            for i in range(1, 26)
        ]
    )

    write_file(repo_dir / "src/legacy_auth.rs", legacy_auth)
    write_file(repo_dir / "docs/legacy_migration.md", old_docs)
    write_file(repo_dir / "Cargo.lock", lockfile_v1)
    write_file(repo_dir / "scripts/deploy.sh", "#!/usr/bin/env bash\nset -euo pipefail\necho 'Deploying'\n")
    (repo_dir / "assets").mkdir(parents=True, exist_ok=True)
    (repo_dir / "assets/banner.bin").write_bytes(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR" + bytes(range(128)))

    run_cmd(["git", "add", "."], cwd=repo_dir)
    run_cmd(["git", "commit", "-q", "-m", "initial commit"], cwd=repo_dir)

    write_file(repo_dir / "src/parser.rs", generate_rust_module("Parser", 14, 2))
    write_file(repo_dir / "src/engine.rs", generate_rust_module("Engine", 10, 2))
    write_file(repo_dir / "src/service.ts", generate_ts_service(10, 2))
    (repo_dir / "src/legacy_auth.rs").unlink()
    (repo_dir / "docs/legacy_migration.md").unlink()

    lockfile_v2 = "\n".join(
        [
            f"[[package]]\nname = \"crate-{i}\"\nversion = \"2.1.{i}\"\n"
            f"source = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
            f"checksum = \"{'b' * 64}\"\n"
            for i in range(1, 26)
        ]
    )
    write_file(repo_dir / "Cargo.lock", lockfile_v2)

    deploy_path = repo_dir / "scripts/deploy.sh"
    try:
        deploy_path.chmod(deploy_path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    except OSError:
        pass

    write_file(repo_dir / "src/error.rs", generate_rust_module("Error", 2, 2))
    write_file(
        repo_dir / "tests/service.test.ts",
        "import { describe, it, expect } from 'vitest';\n\ndescribe('api', () => {\n    it('handles abort signals', () => {\n        expect(typeof AbortController).toBe('function');\n    });\n});\n",
    )


def setup_rename_repo(repo_dir: Path) -> None:
    init_repo(repo_dir)

    for i in range(1, 9):
        write_file(
            repo_dir / f"src/old_mod/handler_{i}.rs",
            generate_rust_module(f"Mod{i}", 3, 1),
        )
    run_cmd(["git", "add", "."], cwd=repo_dir)
    run_cmd(["git", "commit", "-q", "-m", "initial modules"], cwd=repo_dir)

    (repo_dir / "src/new_mod").mkdir(parents=True, exist_ok=True)
    for i in range(1, 9):
        old_p = f"src/old_mod/handler_{i}.rs"
        new_p = f"src/new_mod/handler_{i}.rs"
        run_cmd(["git", "mv", old_p, new_p], cwd=repo_dir)
        target = repo_dir / new_p
        text = target.read_text(encoding="utf-8")
        target.write_text(
            text.replace("timeout_ms: u64,", "timeout_ms: u64,\n    pub trace: bool,"),
            encoding="utf-8",
            newline="\n",
        )


def setup_init_repo(repo_dir: Path) -> None:
    init_repo(repo_dir)
    write_file(repo_dir / "README.md", "# Project\n")
    run_cmd(["git", "add", "README.md"], cwd=repo_dir)
    run_cmd(["git", "commit", "-q", "-m", "root"], cwd=repo_dir)

    write_file(repo_dir / "src/main.rs", generate_rust_module("Main", 5, 2))
    write_file(repo_dir / "src/parser.rs", generate_rust_module("Parser", 6, 2))
    write_file(repo_dir / "src/service.ts", generate_ts_service(6, 2))
    run_cmd(["git", "add", "-N", "."], cwd=repo_dir)


def _mix_hex(base_hex: str, target_hex: str, ratio: float) -> str:
    b = base_hex.lstrip("#")
    t = target_hex.lstrip("#")
    r = round(int(b[0:2], 16) * (1 - ratio) + int(t[0:2], 16) * ratio)
    g = round(int(b[2:4], 16) * (1 - ratio) + int(t[2:4], 16) * ratio)
    bl = round(int(b[4:6], 16) * (1 - ratio) + int(t[4:6], 16) * ratio)
    return f"#{r:02x}{g:02x}{bl:02x}"


def generate_svg_chart(
    output_path: Path,
    bars: list[tuple[str, int, str, str]],
    baseline_tokens: int,
) -> None:
    """
    bars: list of (label, token_count, sublabel, fill_color)
    """
    width = 720
    pad_x = 20
    header_h = 46
    body_y = header_h + 12
    row_h = 44
    bar_x = 184
    bar_h = 22
    bar_max_w = 364
    count_x = 616
    badge_x = 626
    badge_w = width - pad_x - badge_x  # 74

    grid_top = body_y + 2
    grid_bottom = body_y + (len(bars) - 1) * row_h + 37
    axis_y = grid_bottom + 13
    height = axis_y + 16

    defs = [
        "<defs>",
        "  <style>",
        '    .bg { fill: #0d1117; stroke: #30363d; stroke-width: 1; }',
        '    .divider { stroke: #21262d; stroke-width: 1; }',
        '    .grid { stroke: #21262d; stroke-width: 1; stroke-dasharray: 2 3; }',
        '    .grid-zero { stroke: #30363d; stroke-width: 1; }',
        '    .title { font: 700 14.5px -apple-system, BlinkMacSystemFont, "Segoe UI", Helvetica, Arial, sans-serif; fill: #f0f6fc; }',
        '    .meta { font: 400 11.5px -apple-system, BlinkMacSystemFont, "Segoe UI", Helvetica, Arial, sans-serif; fill: #8b949e; }',
        '    .axis { font: 500 10px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; fill: #6e7681; }',
        '    .label { font: 600 12px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; fill: #e6edf3; }',
        '    .sub { font: 400 11px -apple-system, BlinkMacSystemFont, "Segoe UI", Helvetica, Arial, sans-serif; fill: #8b949e; }',
        '    .count { font: 600 12.5px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; fill: #f0f6fc; font-variant-numeric: tabular-nums; }',
        '    .badge-text { font: 600 10.5px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }',
        '    .track { fill: #1b212a; }',
        "  </style>",
    ]

    for idx, (_, _, _, color) in enumerate(bars):
        c_start = _mix_hex(color, "#0d1117", 0.18)
        c_end = _mix_hex(color, "#ffffff", 0.12)
        defs.extend([
            f'  <linearGradient id="bar-grad-{idx}" x1="0%" y1="0%" x2="100%" y2="0%">',
            f'    <stop offset="0%" stop-color="{c_start}"/>',
            f'    <stop offset="100%" stop-color="{c_end}"/>',
            "  </linearGradient>",
        ])
    defs.append("</defs>")

    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" role="img" aria-label="better-git-diff token comparison">',
        *defs,
        f'<rect class="bg" x="0.5" y="0.5" width="{width - 1}" height="{height - 1}" rx="8"/>',
        f'<text class="title" x="{pad_x}" y="30">Token Usage Comparison</text>',
        f'<text class="meta" x="{width - pad_x}" y="29" text-anchor="end">o200k_base · lower is better</text>',
        f'<line class="divider" x1="{pad_x}" y1="{header_h + 0.5}" x2="{width - pad_x}" y2="{header_h + 0.5}"/>',
    ]

    for pct in (0, 25, 50, 75, 100):
        gx = bar_x + round(bar_max_w * (pct / 100.0))
        cls = "grid-zero" if pct == 0 else "grid"
        anchor = "start" if pct == 0 else ("end" if pct == 100 else "middle")
        parts.append(
            f'<line class="{cls}" x1="{gx + 0.5}" y1="{grid_top}" x2="{gx + 0.5}" y2="{grid_bottom}"/>'
        )
        parts.append(
            f'<text class="axis" x="{gx}" y="{axis_y}" text-anchor="{anchor}">{pct}%</text>'
        )

    for idx, (label, toks, sublabel, color) in enumerate(bars):
        y = body_y + idx * row_h
        y_bar = y + 9
        ratio = (toks / baseline_tokens) if baseline_tokens > 0 else 0.0
        clamped = min(1.0, max(0.0, ratio))
        bar_w = max(8, round(bar_max_w * clamped)) if toks > 0 else 0

        if idx == 0:
            badge_text = "baseline"
            badge_fill = "#21262d"
            badge_fill_op = "1"
            badge_stroke = "#30363d"
            badge_stroke_op = "1"
            badge_fg = "#8b949e"
        else:
            pct_saved = ((baseline_tokens - toks) / baseline_tokens) * 100.0 if baseline_tokens else 0.0
            if pct_saved >= 0:
                badge_text = f"-{pct_saved:.1f}%"
                tint = color
            else:
                badge_text = f"+{abs(pct_saved):.1f}%"
                tint = "#f85149"
            badge_fill = tint
            badge_fill_op = "0.14"
            badge_stroke = tint
            badge_stroke_op = "0.45"
            badge_fg = _mix_hex(tint, "#ffffff", 0.30)

        parts.extend([
            f'<text class="label" x="{pad_x}" y="{y + 17}">{html.escape(label)}</text>',
            f'<text class="sub" x="{pad_x}" y="{y + 32}">{html.escape(sublabel)}</text>',
            f'<rect class="track" x="{bar_x}" y="{y_bar}" width="{bar_max_w}" height="{bar_h}" rx="4"/>',
        ])
        if bar_w > 0:
            parts.append(
                f'<rect x="{bar_x}" y="{y_bar}" width="{bar_w}" height="{bar_h}" rx="4" fill="url(#bar-grad-{idx})"/>'
            )
        parts.extend([
            f'<text class="count" x="{count_x}" y="{y + 24.5}" text-anchor="end">{toks:,}</text>',
            f'<rect x="{badge_x}" y="{y_bar}" width="{badge_w}" height="{bar_h}" rx="11" '
            f'fill="{badge_fill}" fill-opacity="{badge_fill_op}" stroke="{badge_stroke}" stroke-opacity="{badge_stroke_op}" stroke-width="1"/>',
            f'<text class="badge-text" x="{badge_x + badge_w / 2:.1f}" y="{y + 23.5}" '
            f'text-anchor="middle" fill="{badge_fg}">{html.escape(badge_text)}</text>',
        ])

    parts.append("</svg>")
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text("\n".join(parts) + "\n", encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(
        description="Build better-git-diff and generate realistic multi-table token benchmarks and an SVG chart."
    )
    parser.add_argument(
        "--release",
        action="store_true",
        help="Build with --release before benchmarking",
    )
    parser.add_argument(
        "--keep-temp",
        action="store_true",
        help="Keep ./temp directory after the benchmark finishes",
    )
    parser.add_argument(
        "--svg-out",
        default="benchmark.svg",
        help="Path for the generated README SVG chart (default: benchmark.svg)",
    )
    args = parser.parse_args()

    repo_root = find_repo_root()
    bin_path = build_binary(repo_root, release=args.release)
    temp_root = repo_root / "temp"

    refactor_dir = temp_root / "refactor"
    rename_dir = temp_root / "renames"
    init_dir = temp_root / "init_commit"

    try:
        setup_refactor_repo(refactor_dir)
        setup_rename_repo(rename_dir)
        setup_init_repo(init_dir)

        tokenizers = load_tokenizers()

        # ── Table 1: Apples-to-apples lossless compression ──────────────
        base_text = run_cmd(["git", "--no-pager", "diff", "--no-color"], cwd=refactor_dir)
        opt_text = run_cmd(
            [str(bin_path), "--ai", "--all-files", "-d", "--no-color"],
            cwd=refactor_dir,
        )

        base_lines, base_chars = len(base_text.splitlines()), len(base_text)
        opt_lines, opt_chars = len(opt_text.splitlines()), len(opt_text)

        print("## Token Benchmark\n")
        print(
            "Measured on an identical working-tree diff across all tracked files "
            "(`--all-files -d` included so both commands process the exact same file set):\n"
        )
        print(f"- **Baseline:** `git diff` ({base_lines:,} lines | {base_chars:,} chars)")
        print(
            f"- **Target:** `better-git-diff --ai --all-files -d` "
            f"({opt_lines:,} lines | {opt_chars:,} chars)"
        )
        print(
            f"- **Size Reduction:** {format_delta(base_lines, opt_lines)} lines | "
            f"{format_delta(base_chars, opt_chars)} chars\n"
        )
        print("| Model | `git diff` | `better-git-diff` | Improvement |")
        print("| :--- | ---: | ---: | ---: |")

        for spec in tokenizers:
            b_tok = spec.count_fn(base_text)
            o_tok = spec.count_fn(opt_text)
            print(
                f"| {spec.display_name} | {b_tok:,} | {o_tok:,} | "
                f"**{format_delta(b_tok, o_tok)}** |"
            )

        # ── Table 2: Option & filtering comparison ─────────────────────
        print("\n## Option Comparison (Same Working Tree)\n")
        print(
            "> **Note:** Rows without `--all-files` or `-d` omit lockfiles, binaries, "
            "and/or deleted file bodies rather than only compressing formatting. "
            "Their larger drops reflect content filtering, not purely lossless compression.\n"
        )

        option_variants: list[tuple[str, str, list[str]]] = [
            ("`git diff` (baseline)", "Raw Git baseline", ["git", "--no-pager", "diff", "--no-color"]),
            ("`better-git-diff --ai --all-files -d`", "Exact same file set (lossless)", [str(bin_path), "--ai", "--all-files", "-d", "--no-color"]),
            ("`better-git-diff --all-files`", "Omits deleted bodies", [str(bin_path), "--all-files", "--no-color"]),
            ("`better-git-diff` (default)", "Omits lockfile, binary, deleted", [str(bin_path), "--no-color"]),
            ("`better-git-diff -H`", "Human preset; omits noise/deleted", [str(bin_path), "-H", "--no-color"]),
            ("`better-git-diff -H -u`", "Human + untracked files", [str(bin_path), "-H", "-u", "--no-color"]),
            ("`better-git-diff -H -u -d`", "Human + untracked + deleted", [str(bin_path), "-H", "-u", "-d", "--no-color"]),
            ("`better-git-diff --ai`", "AI preset; omits noise/deleted", [str(bin_path), "--ai", "--no-color"]),
            ("`better-git-diff --ai -u`", "AI + untracked files", [str(bin_path), "--ai", "-u", "--no-color"]),
            ("`better-git-diff --ai -u -d`", "AI + untracked + deleted", [str(bin_path), "--ai", "-u", "-d", "--no-color"]),
        ]

        o200k_spec = tokenizers[0]
        base_o200k = o200k_spec.count_fn(base_text)
        tok_by_label: dict[str, int] = {}

        print(f"| Variant | Lines | Chars | `{o200k_spec.short_name}` | vs `git diff` | Scope |")
        print("| :--- | ---: | ---: | ---: | ---: | :--- |")

        for label, note, cmd in option_variants:
            out = run_cmd(cmd, cwd=refactor_dir)
            toks = o200k_spec.count_fn(out)
            tok_by_label[label] = toks
            delta = "baseline" if label.startswith("`git diff`") else f"**{format_delta(base_o200k, toks)}**"
            print(f"| {label} | {len(out.splitlines()):,} | {len(out):,} | {toks:,} | {delta} | {note} |")

        # ── Table 3: Scenario comparison ───────────────────────────────
        print("\n## Scenario Benchmark (`git diff` vs `better-git-diff --ai --all-files -d`)\n")
        print("| Scenario | `git diff` (`o200k_base`) | `better-git-diff` (`o200k_base`) | Improvement | When it applies |")
        print("| :--- | ---: | ---: | ---: | :--- |")

        scenarios: list[tuple[str, Path, list[str], list[str], str]] = [
            (
                "Large Refactor",
                refactor_dir,
                ["git", "--no-pager", "diff", "--no-color"],
                [str(bin_path), "--ai", "--all-files", "-d", "--no-color"],
                "Multi-file feature work with edits, deletions, and lockfile churn",
            ),
            (
                "Renames & Moves",
                rename_dir,
                ["git", "--no-pager", "diff", "--staged", "--no-color"],
                [str(bin_path), "--ai", "--all-files", "-d", "--staged", "--no-color"],
                "Directory reorganization via `git mv` with small edits",
            ),
            (
                "Init / New Files",
                init_dir,
                ["git", "--no-pager", "diff", "--no-color"],
                [str(bin_path), "--ai", "--all-files", "-d", "--no-color"],
                "Scaffolding new modules (omits redundant `+` prefix on added files)",
            ),
        ]

        for name, cwd, g_cmd, b_cmd, desc in scenarios:
            g_out = run_cmd(g_cmd, cwd=cwd)
            b_out = run_cmd(b_cmd, cwd=cwd)
            g_tok = o200k_spec.count_fn(g_out)
            b_tok = o200k_spec.count_fn(b_out)
            print(f"| **{name}** | {g_tok:,} | {b_tok:,} | **{format_delta(g_tok, b_tok)}** | {desc} |")

        svg_path = repo_root / args.svg_out
        chart_bars = [
            ("git diff", base_o200k, "Baseline", "#484f58"),
            ("--ai --all-files -d", tok_by_label["`better-git-diff --ai --all-files -d`"], "Lossless (same file set)", "#388bfd"),
            ("--ai -u", tok_by_label["`better-git-diff --ai -u`"], "Everyday AI + untracked", "#2ea043"),
            ("--ai", tok_by_label["`better-git-diff --ai`"], "AI preset (noise filtered)", "#3fb950"),
        ]
        generate_svg_chart(svg_path, chart_bars, base_o200k)
        print(f"\n_Generated SVG chart at `{args.svg_out}`._")

    finally:
        if not args.keep_temp and temp_root.exists():
            shutil.rmtree(temp_root, ignore_errors=True)


if __name__ == "__main__":
    main()