# Homebrew formula for guff (not yet in homebrew-core).
#
#   brew tap dakimura/guff https://github.com/dakimura/guff
#   brew install guff
#
# Update shas when cutting a release (see docs/INSTALL.md).
class Guff < Formula
  desc "Blazing-fast golangci-lint compatible Go linter"
  homepage "https://github.com/dakimura/guff"
  version "0.12.0"
  license "GPL-3.0-only"

  on_macos do
    on_arm do
      url "https://github.com/dakimura/guff/releases/download/v0.12.0/guff_0.12.0_darwin_arm64.tar.gz"
      sha256 "1644643f328ecd18ffecbcf7dead9be0b3947e65a533199eefaa4fb3be24aa46"
    end
    on_intel do
      url "https://github.com/dakimura/guff/releases/download/v0.12.0/guff_0.12.0_darwin_amd64.tar.gz"
      sha256 "4a96e3aa7807b9d3c4e7111f4cc38d34229c566c757c1ba14af353b8e2700e98"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/dakimura/guff/releases/download/v0.12.0/guff_0.12.0_linux_arm64.tar.gz"
      sha256 "f6d0da214743be3614989e1ee674ee5bd3e195fb06405c77724d1d2ebe52fa1f"
    end
    on_intel do
      url "https://github.com/dakimura/guff/releases/download/v0.12.0/guff_0.12.0_linux_amd64.tar.gz"
      sha256 "5f26835eb1c6bdaf2878e063b0411f46f4ed41c8621808fcc4d4e027773ea739"
    end
  end

  depends_on "go"

  def install
    bin.install "guff"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/guff version --short")
  end
end
