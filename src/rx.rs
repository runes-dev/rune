fn main() -> std::process::ExitCode {
    rune::exit(rune::cli::run(std::env::args().skip(1)))
}
