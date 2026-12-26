//! Run with cargo run --release -p cords-avatar-codec --example playback_latency.
use cords_avatar_codec::playback::Decoder;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    for (name, bytes) in [
        (
            "looping-a",
            &include_bytes!("../tests/fixtures/looping-a.jxl")[..],
        ),
        (
            "static",
            &include_bytes!("../tests/fixtures/static.jxl")[..],
        ),
    ] {
        for pass in 1..=4 {
            let start = Instant::now();
            let mut decoder = Decoder::new(bytes)?;
            let opened = start.elapsed();
            anyhow::ensure!(decoder.next_frame()?.is_some(), "no first frame");
            println!(
                "{name} {pass} open_us={} first_inclusive_us={}",
                opened.as_micros(),
                start.elapsed().as_micros()
            );
        }
    }
    Ok(())
}
