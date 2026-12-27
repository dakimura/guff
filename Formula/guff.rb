# Homebrew formula for guff (not yet in homebrew-core).
#
#   brew tap dakimura/guff https://github.com/dakimura/guff
#   brew install guff
#
# Update shas when cutting a release (see docs/INSTALL.md).
class Guff < Formula
  desc "Blazing-fast golangci-lint compatible Go linter"
  homepage "https://github.com/dakimura/guff"
  version "0.12.1"
  license "GPL-3.0-only"

  on_macos do
    on_arm do
      url "https://github.com/dakimura/guff/releases/download/v0.12.1/guff_0.12.1_darwin_arm64.tar.gz"
      sha256 "a83337f022d8c5cb0f6fadebc909de7b65e008485078dc63104a2fe2f92bfe78"
    end
    on_intel do
      url "https://github.com/dakimura/guff/releases/download/v0.12.1/guff_0.12.1_darwin_amd64.tar.gz"
      sha256 "3065e3244d98916385f9c2c1e352fc31470cff6091caf52139b70a703360bb7c"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/dakimura/guff/releases/download/v0.12.1/guff_0.12.1_linux_arm64.tar.gz"
      sha256 "cebed7246fe045dc83b8b380e5af66d075ab7b9bd47313d864f45bea95d5bb5c"
    end
    on_intel do
      url "https://github.com/dakimura/guff/releases/download/v0.12.1/guff_0.12.1_linux_amd64.tar.gz"
      sha256 "4c6177c76c63c0cb83589429d0d69b5108b46f76dfe44cc961d7c8bda55bc93c"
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
