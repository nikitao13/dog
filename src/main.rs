mod app;
mod math;
mod palette;
mod pool;
mod render;
mod scene;
#[cfg(test)]
mod tests;
mod ui;

fn main() -> std::io::Result<()> {
    app::main()
}
