fn main() -> std::process::ExitCode {
    ffcraft_core::ensure_platform_image_decoders();
    ffcraft_cli::entry()
}
