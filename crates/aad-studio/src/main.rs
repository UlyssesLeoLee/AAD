//! AAD CLI & server entry point (`aad serve`, `aad demo`, `aad convert`).

use aad_studio::{AadStudio, CreateJobRequest, ExportRequest};
use base64::Engine as _;
use cad_engine::{build_export_bundle, write_export_files, PipelineOptions};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "aad", version = "0.1.0", about = "AAD — AI Auto Drafting 智能 CAD 自动制作系统（复用 Star 项目/工作流/NEMA/审批）")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the AAD HTTP API server (default port 8787).
    Serve {
        /// Bind address, e.g. 127.0.0.1:8787.
        #[arg(long, default_value = "127.0.0.1:8787")]
        bind: String,
        /// Data directory for persisted jobs, sources and exports.
        #[arg(long, default_value = ".aad-data")]
        data_dir: PathBuf,
    },
    /// Run an end-to-end offline demo (sketch CV + parametric template + Star approval + guarded export).
    Demo {
        /// Output directory for demo deliverables.
        #[arg(long, default_value = "output/demo")]
        out: PathBuf,
        /// Working data directory.
        #[arg(long, default_value = ".aad-demo-data")]
        data_dir: PathBuf,
    },
    /// Convert one drawing/sketch/parametric file into CAD deliverables.
    Convert {
        /// Input file path (PNG/BMP/PGM/DXF/PDF/JSON/TXT).
        #[arg(long)]
        input: PathBuf,
        /// Provider: heuristic, openai or auto.
        #[arg(long, default_value = "heuristic")]
        provider: String,
        /// Output directory.
        #[arg(long, default_value = "output/convert")]
        out: PathBuf,
        /// Drawing number override.
        #[arg(long)]
        drawing_no: Option<String>,
        /// Title override.
        #[arg(long)]
        title: Option<String>,
        /// Material override.
        #[arg(long)]
        material: Option<String>,
        /// Calibration target overall length in mm.
        #[arg(long)]
        reference_target_mm: Option<f64>,
        /// Extra prompt hint (e.g. dimensions or structure note).
        #[arg(long)]
        prompt_hint: Option<String>,
        /// Paper size: A0/A1/A2/A3/A4.
        #[arg(long, default_value = "A3")]
        paper: String,
        /// Request production-grade package (still allowed from REVIEW via draft mode unless production requested).
        #[arg(long)]
        production: bool,
        /// Confirm production release (required with --production).
        #[arg(long)]
        confirm: bool,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command.unwrap_or(Commands::Serve {
        bind: "127.0.0.1:8787".into(),
        data_dir: PathBuf::from(".aad-data"),
    }) {
        Commands::Serve { bind, data_dir } => {
            let addr: std::net::SocketAddr = bind.parse()?;
            let studio = AadStudio::bootstrap(data_dir).await?;
            println!("AAD Studio 服务已启动: http://{addr} (API: /api/aad/workspace)");
            aad_studio::http::serve(studio, addr).await?;
        }
        Commands::Demo { out, data_dir } => {
            if data_dir.exists() {
                std::fs::remove_dir_all(&data_dir).ok();
            }
            let studio = AadStudio::bootstrap(data_dir).await?;
            let summary = studio.run_full_demo(&out).await?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
            println!("演示产物目录: {}", out.display());
        }
        Commands::Convert {
            input,
            provider,
            out,
            drawing_no,
            title,
            material,
            reference_target_mm,
            prompt_hint,
            paper,
            production,
            confirm,
        } => {
            let bytes = std::fs::read(&input)?;
            let filename = input.file_name().and_then(|s| s.to_str()).unwrap_or("input.png").to_string();
            let options = PipelineOptions {
                provider,
                paper: parse_paper(&paper),
                drawing_no,
                title,
                material,
                reference_target_mm,
                prompt_hint,
                ..PipelineOptions::default()
            };
            // Run via Star-managed studio when going through full job workflow (CLI lightweight path also runs direct engine).
            let studio = AadStudio::bootstrap(out.join("_aad_pm_data")).await?;
            let job = studio
                .create_job(CreateJobRequest {
                    filename: filename.clone(),
                    content_base64: Some(base64::engine::general_purpose::STANDARD.encode(&bytes)),
                    text: None,
                    options: options.clone(),
                })
                .await?;

            let result = if production {
                let job = if job.state == "REVIEW" {
                    studio.approve_job(job.id, "lead", Some("CLI --confirm 人工确认批准".into())).await?
                } else {
                    job
                };
                studio
                    .export_job(
                        job.id,
                        ExportRequest {
                            production: true,
                            confirm,
                            role: "lead".into(),
                            idempotency_key: None,
                        },
                    )
                    .await?
            } else {
                // Draft preview files (non-production, no merge gate bypass; writes directly from engine bundle for inspection).
                let target = out.join(job.drawing.title_block.drawing_no.clone());
                let bundle = build_export_bundle(&job.drawing, &job.state);
                let files = write_export_files(&target, &job.drawing, &bundle, &job.nema_source)?;
                serde_json::json!({
                    "production": false,
                    "dir": target.to_string_lossy(),
                    "files": files.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
                })
            };
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
    }
    Ok(())
}

fn parse_paper(s: &str) -> domain_cad::PaperSize {
    match s.trim().to_ascii_uppercase().as_str() {
        "A0" => domain_cad::PaperSize::A0,
        "A1" => domain_cad::PaperSize::A1,
        "A2" => domain_cad::PaperSize::A2,
        "A4" => domain_cad::PaperSize::A4,
        _ => domain_cad::PaperSize::A3,
    }
}
