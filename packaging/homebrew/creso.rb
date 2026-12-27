# Written by the CresoEdit release workflow from packaging/homebrew/creso.rb in cresohq/cresoedit.
# Change it there: the next release overwrites this file.
class Creso < Formula
  desc "Chat with coding agents in the terminal"
  homepage "https://github.com/cresohq/cresoedit"
  version "@VERSION@"
  license "GPL-3.0-or-later"

  on_macos do
    on_arm do
      url "https://github.com/cresohq/cresoedit/releases/download/v@VERSION@/creso-cli-@VERSION@-macos-arm64.tar.gz"
      sha256 "@SHA256_MACOS_ARM64@"
    end
    depends_on arch: :arm64
    depends_on macos: :ventura
  end

  on_linux do
    on_intel do
      url "https://github.com/cresohq/cresoedit/releases/download/v@VERSION@/creso-cli-@VERSION@-linux-x86_64.tar.gz"
      sha256 "@SHA256_LINUX_X86_64@"
    end
    on_arm do
      url "https://github.com/cresohq/cresoedit/releases/download/v@VERSION@/creso-cli-@VERSION@-linux-aarch64.tar.gz"
      sha256 "@SHA256_LINUX_AARCH64@"
    end
  end

  def install
    bin.install "creso"
    prefix.install "LICENSE.txt", "Third-Party-Notices"
  end

  test do
    assert_equal "creso #{version}", shell_output("#{bin}/creso --version").strip
    assert_match "claude", shell_output("#{bin}/creso --list-providers")
  end
end
