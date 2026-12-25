use mz_studio_core::{music_clock::sample_at_frame, preview_transport::PreviewTransport};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut preview = PreviewTransport::new(90, 30, 1, 48_000)?;
    preview.play(0);
    let position = preview.tick(48_000)?;
    assert_eq!(position.frame, 30);
    assert_eq!(sample_at_frame(90, 30, 1, 48_000)?, 144_000);
    println!("At sample {}: frame {}", position.sample, position.frame);
    Ok(())
}
