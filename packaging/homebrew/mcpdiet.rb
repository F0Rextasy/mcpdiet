class Mcpdiet < Formula
  desc "Put bloated MCP servers on a token diet: audit waste, compile SKILL.md, and pool warm sessions"
  homepage "https://github.com/F0Rextasy/mcpdiet"
  version "0.3.0"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/F0Rextasy/mcpdiet/releases/download/v#{version}/mcpdiet-v#{version}-aarch64-apple-darwin.tar.gz"
      sha256 "REPLACE_WITH_SHA256_AARCH64_APPLE_DARWIN"
    end

    on_intel do
      url "https://github.com/F0Rextasy/mcpdiet/releases/download/v#{version}/mcpdiet-v#{version}-x86_64-apple-darwin.tar.gz"
      sha256 "REPLACE_WITH_SHA256_X86_64_APPLE_DARWIN"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/F0Rextasy/mcpdiet/releases/download/v#{version}/mcpdiet-v#{version}-x86_64-unknown-linux-musl.tar.gz"
      sha256 "REPLACE_WITH_SHA256_X86_64_UNKNOWN_LINUX_MUSL"
    end
  end

  def install
    bin.install "mcpdiet"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/mcpdiet --version")
  end
end
