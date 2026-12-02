fn main() -> std::process::ExitCode {
    rune::exit(rune::cli::run_rx(std::env::args().skip(1)))
}
