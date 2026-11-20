# zsh completion for the commands of dev shells that direnv loads after
# compinit ran (docs/completions.md). compinit registers completions once,
# from fpath; a dev shell's packages arrive later, on XDG_DATA_DIRS (stdenv
# puts every package's share/ there) and never on fpath. This hook, after
# direnv's own, sees XDG_DATA_DIRS change and registers the completion
# functions of the zsh/site-functions directories that joined: autoload and
# compdef, which work after compinit; a new compinit is not needed. When a
# directory leaves (the shell is left), it drops them again. Outside dev
# shells XDG_DATA_DIRS stays the same: one string comparison per prompt.
_conventions_completions_sync() {
	[[ ${XDG_DATA_DIRS-} == ${_conventions_completions_dirs-} ]] && return
	# Before compinit (its startup file comes later): the next prompt.
	(( $+functions[compdef] )) || return
	local dir file line name cmd
	# Directories gone: forget what was registered from them.
	for dir in ${(k)_conventions_completions}; do
		[[ ":${XDG_DATA_DIRS-}:" == *":${dir%/zsh/site-functions}:"* ]] && continue
		for cmd in ${=_conventions_completions[$dir]}; do
			compdef -d $cmd
		done
		fpath=(${fpath:#$dir})
		unset "_conventions_completions[$dir]"
	done
	# Directories new: register the functions whose commands have none yet
	# (what compinit or a startup file registered stays), and autoload the
	# helpers (`#autoload`).
	local word
	for dir in ${(s.:.)XDG_DATA_DIRS}; do
		dir=$dir/zsh/site-functions
		[[ -d $dir && -z ${_conventions_completions[$dir]-} && ${fpath[(I)$dir]} == 0 ]] || continue
		fpath=($dir $fpath)
		_conventions_completions[$dir]=' '
		for file in $dir/_*(N.,@); do
			read -r line < $file || continue
			name=${file:t}
			if [[ $line == '#autoload'* ]]; then
				autoload -Uz $name
				continue
			fi
			[[ $line == '#compdef '[^-]* ]] || continue
			# A word is `cmd` or `cmd=service`; compdef takes it as it is.
			for word in ${=line#\#compdef }; do
				cmd=${word%%=*}
				(( $+_comps[$cmd] )) && continue
				autoload -Uz $name
				compdef $name $word
				_conventions_completions[$dir]+=" $cmd"
			done
		done
	done
	_conventions_completions_dirs=${XDG_DATA_DIRS-}
}
typeset -gA _conventions_completions
autoload -Uz add-zsh-hook
add-zsh-hook precmd _conventions_completions_sync
add-zsh-hook chpwd _conventions_completions_sync
