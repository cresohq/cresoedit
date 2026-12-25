## Load the shared settings first
source /usr/share/example/conf.d/done.fish

function fish_greeting
    fastfetch
end

# Format man pages
set -x MANROFFOPT "-c"
set -x MANPAGER "sh -c 'col -bx | bat -l man -p'"
set -U __done_min_cmd_duration 10000

if test -f ~/.fish_profile
  source ~/.fish_profile
end

fish_add_path ~/.local/bin ~/.cargo/bin

function __history_previous_command
  switch (commandline -t)
  case "!"
    commandline -t $history[1]; commandline -f repaint
  case "*"
    commandline -i !
  end
end

if [ "$fish_key_bindings" = fish_vi_key_bindings ];
  bind -Minsert ! __history_previous_command
else
  bind '$' __history_previous_command
end

function backup --argument filename
    cp $filename $filename.bak
end

function copy
    set count (count $argv | tr -d \n)
    if test "$count" = 2; and test -d "$argv[1]"
        set from (echo $argv[1] | string trim --right --chars=/)
        command cp -r $from $argv[2]
    else
        command cp $argv
    end
end

function undo
    git reset HEAD^
end

{
    echo grouped
    if test -n "$EDITOR"
        EDITOR=vim git commit --amend
    end
}

for file in *.txt
    while read -l line
        echo "$line"; or break
    end <$file
end

alias l.="eza -a | grep -e '^\.'"  # show only dotfiles
alias ...='cd ../..'
alias cleanup='sudo pacman -Rns (pacman -Qtdq)'
zoxide init fish | source
