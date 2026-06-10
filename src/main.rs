use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use serde_json::json;
use verdict::prelude::*;
use verdict::llm::OpenAiCompatibleProvider;

// ============================================================================
// Constants
// ============================================================================

const BASE_URL: &str = "http://192.168.178.166:4141/v1";
const API_KEY: &str = "sk-llmp-239b82f7192fd75bff9300d1391bacafe049144a19f84d6d26f9cbc5cfb944d9.MainPC";
const SONNET: &str = "claude-sonnet-4-6";
const HAIKU: &str = "claude-haiku-4-5-20251001";
const OPUS: &str = "claude-opus-4-7";

// ============================================================================
// Shared State
// ============================================================================

struct State {
    description: String,
    python_bin: String,
    temp_dir_path: PathBuf,
    generated_tests: String,
    current_code: String,
    iteration: u32,
}

// ============================================================================
// Helper Functions
// ============================================================================

/// Build an LLM client for the given model
fn build_llm_client(model: &str) -> Arc<LlmClient> {
    let provider = OpenAiCompatibleProvider::new(
        BASE_URL.to_string(),
        API_KEY.to_string(),
        model.to_string(),
    );
    Arc::new(LlmClient::new(Arc::new(provider)))
}

/// Find Python executable in PATH
fn find_python() -> Option<String> {
    // Try "python" first
    if Command::new("python")
        .args(&["--version"])
        .output()
        .is_ok()
    {
        return Some("python".to_string());
    }

    // Try "python3"
    if Command::new("python3")
        .args(&["--version"])
        .output()
        .is_ok()
    {
        return Some("python3".to_string());
    }

    None
}

/// Write solution.py and test_solution.py to the directory
fn write_files(dir: &Path, code: &str, tests: &str) {
    std::fs::write(dir.join("solution.py"), code).expect("failed to write solution.py");
    std::fs::write(dir.join("test_solution.py"), tests).expect("failed to write test_solution.py");
}

/// Run pytest and return output
fn run_pytest(dir: &Path, python_bin: &str) -> String {
    let output = Command::new(python_bin)
        .args(&["-m", "pytest", "test_solution.py", "--tb=short", "-q"])
        .current_dir(dir)
        .output()
        .expect("failed to run pytest");

    let mut result = String::new();
    result.push_str(&String::from_utf8_lossy(&output.stdout));
    result.push_str(&String::from_utf8_lossy(&output.stderr));
    result
}

/// Check if tests passed by looking for success indicators
fn tests_passed(output: &str) -> bool {
    let lower = output.to_lowercase();
    lower.contains("passed") && !lower.contains("failed") && !lower.contains("error")
}

/// Strip markdown code fences from LLM output (```python ... ``` or ``` ... ```)
fn strip_code_fences(s: &str) -> String {
    let s = s.trim();
    // Remove opening fence: ```python, ```py, ``` etc.
    let s = if let Some(rest) = s.strip_prefix("```") {
        // Skip the language tag line if present
        let after = rest.trim_start_matches(|c: char| c.is_alphabetic());
        after.trim_start_matches('\n').trim_start_matches('\r')
    } else {
        s
    };
    // Remove closing fence
    let s = if let Some(idx) = s.rfind("```") {
        s[..idx].trim_end()
    } else {
        s.trim_end()
    };
    s.to_string()
}

// ============================================================================
// Pipeline Construction
// ============================================================================

#[tokio::main]
async fn main() {
    // Get function description from CLI or stdin
    let description = std::env::args().nth(1).unwrap_or_else(|| {
        print!("Describe the function to implement: ");
        use std::io::{self, Write};
        let _ = io::stdout().flush();
        io::stdin()
            .lines()
            .next()
            .expect("failed to read from stdin")
            .expect("failed to read line from stdin")
    });

    // Find Python
    let python_bin = find_python().unwrap_or_else(|| {
        eprintln!("Error: Python not found. Install Python and pytest (pip install pytest).");
        std::process::exit(1);
    });

    // Create temporary directory
    let temp_dir = tempfile::tempdir().expect("failed to create temp directory");
    let temp_dir_path = temp_dir.path().to_path_buf();

    // Initialize shared state
    let state = Arc::new(Mutex::new(State {
        description: description.clone(),
        python_bin: python_bin.clone(),
        temp_dir_path: temp_dir_path.clone(),
        generated_tests: String::new(),
        current_code: String::new(),
        iteration: 1,
    }));

    println!("Generating tests for: {}", description);

    // ========================================================================
    // Step 1: Generate Tests
    // ========================================================================

    let state_gen_tests = Arc::clone(&state);
    let generate_tests_step = AgentStep {
        name: "generate_tests".into(),
        guard_in: Guard::None,
        action: StepAction::Custom(Arc::new(move |_ctx| {
            let state = Arc::clone(&state_gen_tests);
            tokio::task::block_in_place(|| {
                tokio::runtime::Handle::current().block_on(async {
                    let description = state.lock().unwrap().description.clone();
                    let client = build_llm_client(SONNET);
                    let req = LlmRequest {
                        system: "You are a test writer. Given a function description, write a pytest test file.\n\nCRITICAL RULES:\n1. The test file MUST start with exactly this line: `from solution import <function_name>`\n2. Do NOT define the function in the test file. Do NOT include any implementation.\n3. Write 6-10 test cases using `def test_*():` functions with `assert` statements.\n4. Output ONLY the raw Python test file — no explanation, no markdown fences, no code blocks.\n5. The file must be importable as-is by pytest.\n\nExample format:\nfrom solution import my_function\n\ndef test_basic():\n    assert my_function(1) == expected_value\n\ndef test_edge_case():\n    assert my_function(0) == expected_value".into(),
                        user: description,
                        model: SONNET.to_string(),
                        max_tokens: Some(2000),
                        history: None,
                        temperature: None,
                    };
                    let resp = client
                        .complete(req)
                        .await
                        .map_err(|e| StepError::ActionFailed { reason: format!("{}", e) })?;
                    let tests = resp.content.clone();
                    state.lock().unwrap().generated_tests = tests.clone();
                    println!("\n--- Generated Tests ---");
                    println!("{}", tests);
                    println!("---\n");
                    Ok(StepOutput::new(tests))
                })
            })
        })),
        guard_out: Guard::NonEmptyOutput,
        verdict: Verdict::Automated(Guard::NonEmptyOutput),
        tools: ToolSet::None,
        injection_protection: InjectionProtection::Strict,
        output_schema: None,
        dependencies: vec![],
        parallel: false,
    };

    // ========================================================================
    // Step 2: Generate Initial Code
    // ========================================================================

    let state_gen_code = Arc::clone(&state);
    let generate_code_step = AgentStep {
        name: "generate_code".into(),
        guard_in: Guard::None,
        action: StepAction::Custom(Arc::new(move |_ctx| {
            let state = Arc::clone(&state_gen_code);
            tokio::task::block_in_place(|| {
                tokio::runtime::Handle::current().block_on(async {
                    let (description, tests) = {
                        let s = state.lock().unwrap();
                        (s.description.clone(), s.generated_tests.clone())
                    };
                    let client = build_llm_client(HAIKU);
                    let user = format!(
                        "Function description:\n{}\n\nTests to pass:\n{}",
                        description, tests
                    );
                    let req = LlmRequest {
                        system: "You are a Python developer. Write a Python function that makes the following pytest tests pass.\n\nCRITICAL RULES:\n1. The test file imports from `solution` — your code IS the solution module.\n2. Output ONLY the raw Python source code of the function — no explanation, no markdown fences, no code blocks, no import statements.\n3. The function name must exactly match what the tests import.\n4. Do NOT include any test code.".into(),
                        user,
                        model: HAIKU.to_string(),
                        max_tokens: Some(2000),
                        history: None,
                        temperature: None,
                    };
                    let resp = client
                        .complete(req)
                        .await
                        .map_err(|e| StepError::ActionFailed { reason: format!("{}", e) })?;
                    let code = strip_code_fences(&resp.content);
                    state.lock().unwrap().current_code = code.clone();
                    Ok(StepOutput::new(code))
                })
            })
        })),
        guard_out: Guard::NonEmptyOutput,
        verdict: Verdict::Automated(Guard::NonEmptyOutput),
        tools: ToolSet::None,
        injection_protection: InjectionProtection::Strict,
        output_schema: None,
        dependencies: vec!["generate_tests".into()],
        parallel: false,
    };

    // ========================================================================
    // Step 3 (inside loop): Run Tests
    // ========================================================================

    let state_run = Arc::clone(&state);
    let run_tests_step = AgentStep {
        name: "run_tests".into(),
        guard_in: Guard::None,
        action: StepAction::Custom(Arc::new(move |_ctx| {
            let state = Arc::clone(&state_run);
            let (code, tests, dir_path, python_bin, iter) = {
                let s = state.lock().unwrap();
                (
                    s.current_code.clone(),
                    s.generated_tests.clone(),
                    s.temp_dir_path.clone(),
                    s.python_bin.clone(),
                    s.iteration,
                )
            };
            println!("[Iteration {}] Running tests...", iter);
            write_files(&dir_path, &code, &tests);
            let output = run_pytest(&dir_path, &python_bin);
            Ok(StepOutput::new(output))
        })),
        guard_out: Guard::NonEmptyOutput,
        verdict: Verdict::Automated(Guard::NonEmptyOutput),
        tools: ToolSet::None,
        injection_protection: InjectionProtection::Strict,
        output_schema: None,
        dependencies: vec!["fix_code".into()],
        parallel: false,
    };

    // ========================================================================
    // Step 4 (inside loop): Check Result
    // ========================================================================

    let check_result_step = AgentStep {
        name: "check_result".into(),
        guard_in: Guard::None,
        action: StepAction::Custom(Arc::new(move |ctx| {
            // Read the run_tests output from step results
            let pytest_output = ctx
                .step_results
                .get("run_tests")
                .map(|r| r.output.raw.as_str())
                .unwrap_or("");

            if tests_passed(pytest_output) {
                println!("  ✓ All tests passed");
                Ok(StepOutput::new("SUCCESS".to_string()))
            } else {
                let preview: String = pytest_output.lines().take(10).collect::<Vec<_>>().join("\n");
                println!("  ✗ Tests failed:\n{}", preview);
                Ok(StepOutput::new(pytest_output.to_string()))
            }
        })),
        guard_out: Guard::NonEmptyOutput,
        verdict: Verdict::Automated(Guard::NonEmptyOutput),
        tools: ToolSet::None,
        injection_protection: InjectionProtection::Strict,
        output_schema: None,
        dependencies: vec!["run_tests".into()],
        parallel: false,
    };

    // ========================================================================
    // Step 5 (inside loop): Fix Code
    // ========================================================================

    let state_fix = Arc::clone(&state);
    let fix_code_step = AgentStep {
        name: "fix_code".into(),
        guard_in: Guard::None,
        action: StepAction::Custom(Arc::new(move |ctx| {
            // Get the failures from check_result (if available from previous loop iteration)
            let failures = ctx
                .step_results
                .get("check_result")
                .map(|r| r.output.raw.as_str())
                .unwrap_or("");

            // If already successful, propagate SUCCESS so the loop condition triggers
            if failures == "SUCCESS" {
                return Ok(StepOutput::new("SUCCESS".to_string()));
            }

            // If no prior check_result (first loop iteration), skip fix and return current code unchanged
            if !ctx.step_results.contains_key("check_result") {
                let state = Arc::clone(&state_fix);
                let current_code = state.lock().unwrap().current_code.clone();
                return Ok(StepOutput::new(current_code));
            }

            let state = Arc::clone(&state_fix);
            tokio::task::block_in_place(|| {
                tokio::runtime::Handle::current().block_on(async {
                    let (description, tests, current_code, iter) = {
                        let mut s = state.lock().unwrap();
                        s.iteration += 1;
                        (
                            s.description.clone(),
                            s.generated_tests.clone(),
                            s.current_code.clone(),
                            s.iteration,
                        )
                    };
                    // Tiered model selection: Sonnet for iterations 1-2, Opus for 3+
                    let model = if iter <= 2 { SONNET } else { OPUS };
                    println!("[Iteration {}] Fixing code with {}...", iter, model);
                    let client = build_llm_client(model);
                    let user = format!(
                        "Function description:\n{}\n\nTests:\n{}\n\nCurrent code:\n{}\n\nTest failures:\n{}",
                        description, tests, current_code, failures
                    );
                    let req = LlmRequest {
                        system: "You are an expert Python debugger. Fix the Python code to make the failing tests pass. Output ONLY the corrected Python source code — no explanation, no markdown fences, no code blocks.".into(),
                        user,
                        model: model.to_string(),
                        max_tokens: Some(2000),
                        history: None,
                        temperature: None,
                    };
                    let resp = client
                        .complete(req)
                        .await
                        .map_err(|e| StepError::ActionFailed { reason: format!("{}", e) })?;
                    let new_code = strip_code_fences(&resp.content);
                    state.lock().unwrap().current_code = new_code.clone();
                    Ok(StepOutput::new(new_code))
                })
            })
        })),
        guard_out: Guard::NonEmptyOutput,
        verdict: Verdict::Automated(Guard::NonEmptyOutput),
        tools: ToolSet::None,
        injection_protection: InjectionProtection::Strict,
        output_schema: None,
        dependencies: vec![],
        parallel: false,
    };

    // ========================================================================
    // Custom Guard: Check for "SUCCESS" in check_result step output
    // ========================================================================
    let success_check_guard = Guard::Custom(Arc::new(|ctx| {
        // Check the check_result step output for SUCCESS
        if let Some(check_result) = ctx.step_results.get("check_result") {
            if check_result.output.raw.contains("SUCCESS") {
                return Ok(());
            }
        }
        Err(GuardError::Failed {
            guard: "success_check".to_string(),
            reason: "check_result step does not contain SUCCESS".to_string(),
        })
    }));

    // ========================================================================
    // LoopUntil Step
    // ========================================================================

    let loop_body_pipeline = Pipeline {
        name: "tdd_iteration".into(),
        steps: vec![fix_code_step, run_tests_step, check_result_step],
        on_failure: FailureMode::Abort,
        max_retries: 0,
    };

    let loop_step = AgentStep {
        name: "tdd_loop".into(),
        guard_in: Guard::None,
        action: StepAction::LoopUntil {
            body: Box::new(StepAction::SubPipeline(Box::new(loop_body_pipeline))),
            condition: success_check_guard,
            max_iterations: 8,
            on_iteration_failure: IterationFailureMode::Retry,
        },
        guard_out: Guard::NonEmptyOutput,
        verdict: Verdict::Automated(Guard::NonEmptyOutput),
        tools: ToolSet::None,
        injection_protection: InjectionProtection::Strict,
        output_schema: None,
        dependencies: vec!["generate_code".into()],
        parallel: false,
    };

    // ========================================================================
    // Top-Level Pipeline
    // ========================================================================

    let pipeline = Pipeline {
        name: "micro_agent".into(),
        steps: vec![generate_tests_step, generate_code_step, loop_step],
        on_failure: FailureMode::Abort,
        max_retries: 0,
    };

    // ========================================================================
    // Run the Pipeline
    // ========================================================================

    // Create a minimal agent to satisfy the runner API
    let agent = Agent {
        name: "micro_agent".into(),
        description: "Micro Agent for TDD-based code generation".into(),
        pipeline: pipeline.clone(),
        tools: ToolSet::None,
        skills: SkillSet {
            skills: vec![],
        },
        policy: AgentPolicy::default(),
    };

    let mut runner = PipelineRunner::new().with_llm_client(build_llm_client(SONNET));

    let result = runner
        .run(&pipeline, &agent, json!({"description": description}))
        .await;

    // ========================================================================
    // Handle Result
    // ========================================================================

    match result {
        Ok(pipeline_result) => {
            let final_code = state.lock().unwrap().current_code.clone();
            let iterations = state.lock().unwrap().iteration;
            println!("\n=== Final Solution ===");
            println!("{}", final_code);
            println!("\n=== Summary: Completed in {} iteration(s) ===", iterations);

            // ================================================================
            // Monitoring Server — browse the audit log in your browser
            // ================================================================
            // Build a PipelineTrace from the step results so the /api/trace
            // endpoint shows which steps ran and whether they passed.
            let mut trace = PipelineTrace::new();
            for name in &pipeline_result.steps_passed {
                trace.append(TraceEntry {
                    step_name: name.clone(),
                    status: "passed".to_string(),
                    timestamp: chrono::Utc::now(),
                });
            }
            for name in &pipeline_result.steps_failed {
                trace.append(TraceEntry {
                    step_name: name.clone(),
                    status: "failed".to_string(),
                    timestamp: chrono::Utc::now(),
                });
            }

            let monitor = MonitoringServer::new(pipeline_result.audit_log, trace);
            let addr: std::net::SocketAddr = "127.0.0.1:9001".parse().unwrap();

            println!("\n📊 Monitoring dashboard: http://127.0.0.1:9001");
            println!("   /api/entries  — full audit log (JSON)");
            println!("   /api/trace    — step trace (JSON)");
            println!("   (server runs for 60 seconds then exits)\n");

            // Spawn server; keep it alive for 60 s so you can open a browser
            let server_handle = tokio::spawn(async move {
                if let Err(e) = monitor.serve(addr).await {
                    eprintln!("Monitoring server error: {}", e);
                }
            });

            tokio::time::sleep(tokio::time::Duration::from_secs(60)).await;
            server_handle.abort();
        }
        Err(e) => {
            eprintln!("Pipeline failed: {:?}", e);
            std::process::exit(1);
        }
    }

    // Keep temp_dir alive until here
    drop(temp_dir);
}
