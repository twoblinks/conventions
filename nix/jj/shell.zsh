# zsh completion for `jj wt`, `jj wr` and `jt`, sourced after shell.sh.
#
# jj's completion (`_jj` of the jj package, or `source <(COMPLETE=zsh jj)`)
# completes from `$words`. This one rewrites them and calls it: a workspace
# name completes like `jj workspace forget NAME`, the revision after `-r`
# like `jj new REV`. Everything else goes to jj's completion unchanged.
_jj_conventions() {
	if [[ $service == jt ]]; then
		words=(jj wt "${(@)words[2,-1]}")
		(( CURRENT++ ))
	fi
	if [[ ${words[2]} == (wt|wr) ]]; then
		if [[ ${words[2]} == wt && ${words[CURRENT-1]} == (-r|--revision) ]]; then
			words=(jj new "${words[CURRENT]}")
			CURRENT=3
		elif (( CURRENT == 3 )); then
			words=(jj workspace forget "${words[3]}")
			CURRENT=4
		else
			return 1
		fi
	fi
	"${_jj_conventions_next:-_default}" "$@"
	local ret=$?
	# The jj package's `_jj`, at its first call, only defines its completer
	# and registers that for jj: take over again and call it.
	if [[ ${_comps[jj]-} != _jj_conventions ]]; then
		_jj_conventions_register
		"${_jj_conventions_next:-_default}" "$@"
		ret=$?
	fi
	return ret
}

# compinit, which defines compdef and finds `_jj`, usually runs later in
# the startup files: register at the first prompt.
_jj_conventions_register() {
	add-zsh-hook -d precmd _jj_conventions_register
	(( $+functions[compdef] )) || return
	if [[ ${_comps[jj]-} != _jj_conventions ]]; then
		_jj_conventions_next=${_comps[jj]-}
	fi
	compdef _jj_conventions jj jt
}
autoload -Uz add-zsh-hook
add-zsh-hook precmd _jj_conventions_register
