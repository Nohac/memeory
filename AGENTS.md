# AGENTS.md - Guidelines for Agentic Coding

## Build/Lint/Test Commands
- Build: `cargo build`
- Run: `cargo run`
- Test all: `cargo test`
- Test single: `cargo test test_name`
- Lint: `cargo clippy`
- Format: `cargo fmt`
- Check: `cargo check`

## Code Style Guidelines
- **Formatting**: Follow Rust standard formatting with `cargo fmt`
- **Imports**: Group standard library, external crates, then local modules
- **Types**: Use strong typing; prefer Result<T, E> for error handling
- **Naming**:
  - snake_case for variables, functions, modules
  - CamelCase for types, traits, enums
  - SCREAMING_CASE for constants
- **Error Handling**: Use Result and ? operator; avoid unwrap/expect in production code
- **Documentation**: Document public APIs with /// comments
- **Testing**: Write unit tests in the same file as the code being tested

## Project Structure
- Follow standard Rust module system
- Keep modules focused on single responsibility
- Use lib.rs for shared functionality