# Written by the CresoEdit release workflow from packaging/homebrew/cresocli.rb in cresohq/cresoedit.
# Change it there: the next release overwrites this file.
class Cresocli < Formula
  desc "Chat with coding agents in the terminal"
  homepage "https://github.com/cresohq/cresoedit"
  version "@VERSION@"
  license "GPL-3.0-or-later"

  on_macos do
    on_arm do
      url "https://github.com/cresohq/cresoedit/releases/download/v@VERSION@/cresocli-@VERSION@-macos-arm64.tar.gz"
      sha256 "@SHA256_MACOS_ARM64@"
    end
    depends_on arch: :arm64
    depends_on macos: :ventura
  end

  on_linux do
    on_intel do
      url "https://github.com/cresohq/cresoedit/releases/download/v@VERSION@/cresocli-@VERSION@-linux-x86_64.tar.gz"
      sha256 "@SHA256_LINUX_X86_64@"
    end
    on_arm do
      url "https://github.com/cresohq/cresoedit/releases/download/v@VERSION@/cresocli-@VERSION@-linux-aarch64.tar.gz"
      sha256 "@SHA256_LINUX_AARCH64@"
    end
  end

  def install
    bin.install "cresocli"
    prefix.install "LICENSE.txt", "Third-Party-Notices"
  end

  test do
    assert_equal "cresocli #{version}", shell_output("#{bin}/cresocli --version").strip
    assert_match "claude", shell_output("#{bin}/cresocli --list-providers")
  end
end
