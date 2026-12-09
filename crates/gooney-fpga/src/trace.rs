use std::error::Error;

pub fn generate_trace(
    _firmware_path: &str,
    _output_path: Option<&str>,
) -> Result<(), Box<dyn Error>> {
    Err("RTL retirement/cycle trace capture is not implemented; no trace file was generated".into())
}
