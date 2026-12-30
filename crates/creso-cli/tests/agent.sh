#!/bin/sh
# An agent for the tests with real processes (`programs.rs`). It speaks ACP, notes every prompt and
# every answer to its questions in $PROBE_LOG, and answers each prompt: after a moment when the
# prompt contains `slow`, after a permission when it contains `ask`, and never with `wait`.

case " $* " in
*" acp "*) ;;
*) echo "1.0.0"; exit 0 ;;
esac

say() { printf '{"jsonrpc":"2.0",%s}\n' "$1"; }
note() { printf '%s\n' "$1" >>"$PROBE_LOG"; }
text() {
    say '"method":"session/update","params":{"sessionId":"probe","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"'"$1"'"}}}'
}
end() { say '"id":'"$1"',"result":{"stopReason":"end_turn"}'; }

note "agent $$ $PWD"
asked=
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
    case $line in
    *'"session/prompt"'*)
        prompt=$(printf '%s' "$line" | sed -n 's/.*"text":"\([^"]*\)".*/\1/p' | sed 's/.*\\n//')
        note "prompt $prompt"
        case $prompt in *slow*) sleep 2 ;; esac
        case $prompt in
        *ask*)
            asked=$id
            say '"id":1000,"method":"session/request_permission","params":{"sessionId":"probe","toolCall":{"toolCallId":"t","title":"Run it","kind":"execute"},"options":[{"optionId":"yes","name":"Allow","kind":"allow_once"},{"optionId":"no","name":"Reject","kind":"reject_once"}]}'
            ;;
        *wait*) ;;
        *)
            text "Answer to $prompt"
            end "$id"
            ;;
        esac
        ;;
    *'"session/new"'*) say '"id":'"$id"',"result":{"sessionId":"probe"}' ;;
    *'"initialize"'*) say '"id":'"$id"',"result":{"protocolVersion":1,"agentCapabilities":{}}' ;;
    *'"method"'*) [ -z "$id" ] || say '"id":'"$id"',"result":{}' ;;
    *'"optionId"'*)
        note "answer $(printf '%s' "$line" | sed -n 's/.*"optionId":"\([^"]*\)".*/\1/p')"
        text "Thank you"
        end "$asked"
        ;;
    esac
done
