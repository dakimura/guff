# Homebrew formula for guff (not yet in homebrew-core).
#
#   brew tap dakimura/guff https://github.com/dakimura/guff
#   brew install guff
#
# Update shas when cutting a release (see docs/INSTALL.md).
class Guff < Formula
  desc "Blazing-fast golangci-lint compatible Go linter"
  homepage "https://github.com/dakimura/guff"
  version "0.10.0"
  license "GPL-3.0-only"

  on_macos do
    on_arm do
      url "https://github.com/dakimura/guff/releases/download/v0.10.0/guff_0.10.0_darwin_arm64.tar.gz"
      sha256 "d839d770b6714406e3d7048030ee10d4ee8abdd7627f658c765af99eef587258"
    end
    on_intel do
      url "https://github.com/dakimura/guff/releases/download/v0.10.0/guff_0.10.0_darwin_amd64.tar.gz"
      sha256 "17af5d8dc294295e21e8819a7f5896fdb2368cc0481fe5a2fe223d1d05ef49fc"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/dakimura/guff/releases/download/v0.10.0/guff_0.10.0_linux_arm64.tar.gz"
      sha256 "c018ac63c1c10157db21906094a9d241509eaa3afffe94cb6e9de7b3f21d10e7"
    end
    on_intel do
      url "https://github.com/dakimura/guff/releases/download/v0.10.0/guff_0.10.0_linux_amd64.tar.gz"
      sha256 "2090f04c26cc523b3fbdcc52a38accff1c9d52aa77d5847572b9ccbaf28d84d9"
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
