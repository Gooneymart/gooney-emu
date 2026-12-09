use std::error::Error;

pub fn run_reset_test(_cycles: usize) -> Result<(), Box<dyn Error>> {
    Err("RTL reset testing is not implemented; no reset conditions were exercised".into())
}
