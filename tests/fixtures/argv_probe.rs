use std::env;

fn main() {
    println!("{}", env::var("PROBE_STEP").unwrap());
    println!("{}", env::current_dir().unwrap().file_name().unwrap().to_string_lossy());
    for arg in env::args_os().skip(1) {
        println!("{arg:?}");
    }
    if let Ok(status) = env::var("PROBE_STATUS") {
        std::process::exit(status.parse().unwrap());
    }
}
