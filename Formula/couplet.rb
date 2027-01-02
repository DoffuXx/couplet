# Homebrew builds Couplet from the tag of a release. The tag here has to be the version in Cargo.toml.
class Couplet < Formula
  desc "Terminal inbox for work that needs you, with a Claude Code session per item"
  homepage "https://doffuxx.github.io/couplet/"
  url "https://github.com/DoffuXx/couplet.git", tag: "v0.6.0"
  license "MIT"
  head "https://github.com/DoffuXx/couplet.git", branch: "main"

  depends_on "rust" => :build
  depends_on "tmux" => :recommended

  def install
    system "cargo", "install", *std_cargo_args
    generate_completions_from_executable(bin/"couplet", shell_parameter_format: :clap)
  end

  test do
    assert_match "## #{version}", shell_output("#{bin}/couplet changelog")
  end
end
