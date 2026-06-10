# Verdict Micro Agent

A standalone Rust CLI binary that implements a Micro Agent workflow using the Verdict framework.

## What It Does

The Micro Agent automatically implements Python functions using test-driven development:

1. **Generate Tests**: AI generates pytest unit tests from a function description
2. **Generate Code**: AI writes Python code to make the tests pass
3. **Iterate**: Automatically runs tests, analyzes failures, and fixes code
4. **Repeat**: Continues up to 5 iterations until all tests pass

## Prerequisites

- Rust toolchain (1.70+)
- Python 3.8+ with pytest installed (`pip install pytest`)
- Access to an LLM endpoint (default: `http://192.168.178.166:4141/v1`)

## Installation

```bash
cargo build --release
```

The binary will be available at `target/release/verdict-micro-agent.exe` (Windows) or `target/release/verdict-micro-agent` (Unix).

## Usage

```bash
# Interactive mode (prompts for description)
verdict-micro-agent

# Command-line argument
verdict-micro-agent "Write a Python function that reverses a string"

# More examples:
verdict-micro-agent "Write a Python function that checks if a number is prime"
verdict-micro-agent "Write a Python function that finds the longest word in a sentence"
```

## Output Example

```
Generating tests for: Write a Python function that reverses a string
[Iteration 1] Running tests...
[Iteration 1] 3 failed, 2 passed
[Iteration 2] Fixing code with claude-opus-4-7...
[Iteration 2] Running tests...
[Iteration 2] All 5 tests passed ✓

=== Final Solution ===
def reverse_string(s: str) -> str:
    return s[::-1]

=== Summary: Completed in 2 iteration(s) ===
```

## LLM Configuration

The agent uses three different models during the workflow:

- **Test Generation**: `claude-sonnet-4-6` (best for test writing)
- **Initial Code**: `claude-haiku-4-5-20251001` (fast, good for simple code)
- **Code Fixing**: `claude-opus-4-7` (powerful for debugging)

### Environment Variables

- `BASE_URL`: LLM endpoint (default: `http://192.168.178.166:4141/v1`)
- `API_KEY`: Authentication token (required for the endpoint)

## Architecture

The workflow is implemented as a Verdict pipeline with:

1. **generate_tests** step: Creates pytest test file
2. **generate_code** step: Writes initial implementation
3. **tdd_loop**: A `LoopUntil` loop that:
   - **run_tests**: Executes pytest and captures output
   - **check_result**: Determines if tests pass
   - **fix_code**: Uses Claude to fix failing tests
   
The loop exits when all tests pass or after 5 iterations.

## How It Works

### Pipeline Flow

```
[generate_tests]
        ↓
[generate_code]
        ↓
[tdd_loop - up to 5 iterations]
    ├─ [run_tests]
    ├─ [check_result] ← Exit loop if "SUCCESS"
    └─ [fix_code] ← Iterate if tests failed
```

### State Management

A shared `Arc<Mutex<State>>` tracks:
- Original function description
- Generated test file contents
- Current Python implementation
- Iteration count
- Temporary directory path
- Python interpreter path

### Custom Steps

All steps use `StepAction::Custom` with async Rust closures that:
- Call LLM APIs via the Verdict framework
- Write files to a temporary directory
- Execute pytest and parse results
- Manage state mutation safely with `Arc<Mutex>`

## Limitations

- Maximum 5 iterations per task (prevents infinite loops)
- Temporary directory is cleaned up after completion
- Requires Python with pytest available in PATH
- Tests must be pytest-compatible
- No support for non-Python code generation

## Development

Build with debug output:

```bash
RUST_LOG=debug cargo run --
```

Run tests:

```bash
cargo test
```

Build release binary:

```bash
cargo build --release
```
