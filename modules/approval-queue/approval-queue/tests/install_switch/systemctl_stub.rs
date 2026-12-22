pub const SYSTEMCTL_STUB: &str = r#"
printf '%s\n' "$*" >> "$TEST_ROOT/calls"
sd="$TEST_ROOT/sd"
mkdir -p "$sd"

unit_file() { printf '%s/%s.%s' "$sd" "$1" "$2"; }
get_val() {
    f=$(unit_file "$1" "$2")
    if [ -f "$f" ]; then cat "$f"; else printf '%s' "$3"; fi
}
set_val() { printf '%s' "$3" > "$(unit_file "$1" "$2")"; }
next_inv() {
    n=0
    [ -f "$sd/inv" ] && n=$(cat "$sd/inv")
    n=$((n + 1))
    printf '%s' "$n" > "$sd/inv"
    printf 'inv-%04d' "$n"
}
bump_show() {
    n=0
    [ -f "$sd/show-count" ] && n=$(cat "$sd/show-count")
    n=$((n + 1))
    printf '%s' "$n" > "$sd/show-count"
    printf '%s' "$n"
}
unit_is_loaded() { [ "$(get_val "$1" loaded yes)" = yes ]; }

shift
case "$1" in
    daemon-reload)
        service_unit="$MODULE_DIR/XDG_CONFIG_HOME.approval-queue/systemd/user/approval-queue-notify.service"
        if grep -qx 'Type=exec' "$service_unit"; then
            : > "$sd/type-exec-loaded"
        fi
        ;;
    enable)
        : > "$sd/enabled"
        ;;
    is-active)
        unit="${3:-}"
        if [ "$CASE" = status-error ]; then exit 1; fi
        if [ "$unit" = graphical-session.target ]; then
            if [ "$CASE" = graphical-missing ] || [ -f "$TEST_ROOT/graphical-missing" ]; then exit 4; fi
            if [ "$CASE" = non-graphical ] || [ -f "$TEST_ROOT/non-graphical" ]; then exit 3; fi
            exit 0
        fi
        if [ "$CASE" = status-error-after-enable ] && [ -f "$sd/enabled" ]; then exit 1; fi
        st=$(get_val "$unit" active inactive)
        if [ "$st" = active ]; then exit 0; fi
        exit 3
        ;;
    show)
        props=""
        shift
        while [ "$#" -gt 1 ]; do
            case "$1" in
                --property=*) props=${1#--property=} ;;
            esac
            shift
        done
        unit="$1"
        is_native_show=no
        [ -x "$XDG_DATA_HOME/approval-queue/bin/native/aegis_command_center" ] && is_native_show=yes
        if [ "$CASE" = show-error ] && [ "$is_native_show" = yes ] && [ "$unit" = approval-queue-notify.service ]; then exit 1; fi
        if [ "$unit" = approval-queue.socket ] && [ "$props" = "ActiveState,SubState" ] && [ -f "$TEST_ROOT/socket-fail-between-checks" ]; then
            ssc=0
            [ -f "$sd/sock-show-count" ] && ssc=$(cat "$sd/sock-show-count")
            ssc=$((ssc + 1))
            printf '%s' "$ssc" > "$sd/sock-show-count"
            if [ "$ssc" -ge 2 ]; then
                mode=$(cat "$TEST_ROOT/socket-fail-between-checks")
                if [ "$mode" = failed ]; then
                    set_val "$unit" active failed
                    set_val "$unit" sub failed
                elif [ "$mode" = dead ]; then
                    set_val "$unit" active active
                    set_val "$unit" sub dead
                fi
            fi
        fi
        if [ "$unit" = approval-queue-notify.service ] && [ "$props" = "ActiveState,SubState,NRestarts,InvocationID" ]; then
            sc=$(bump_show)
            if [ -f "$TEST_ROOT/crash-between-checks" ] && [ "$sc" -ge 2 ]; then
                mode=$(cat "$TEST_ROOT/crash-between-checks")
                if [ "$mode" = pending ]; then
                    set_val "$unit" active activating
                    set_val "$unit" sub auto-restart
                    set_val "$unit" restarts 1
                    set_val "$unit" startlimit yes
                elif [ "$mode" = replaced ]; then
                    set_val "$unit" active active
                    set_val "$unit" sub running
                    set_val "$unit" restarts 1
                    set_val "$unit" inv "$(next_inv)"
                elif [ "$mode" = replaced-zero ]; then
                    set_val "$unit" active active
                    set_val "$unit" sub running
                    set_val "$unit" restarts 0
                    set_val "$unit" inv "$(next_inv)"
                fi
            fi
            if [ -f "$TEST_ROOT/missing-prop" ]; then
                printf 'ActiveState=%s\nSubState=%s\nNRestarts=%s\n' \
                    "$(get_val "$unit" active inactive)" \
                    "$(get_val "$unit" sub dead)" \
                    "$(get_val "$unit" restarts 0)"
                exit 0
            fi
        fi
        old_ifs=$IFS
        IFS=,
        for p in $props; do
            case "$p" in
                ActiveState) printf 'ActiveState=%s\n' "$(get_val "$unit" active inactive)" ;;
                SubState) printf 'SubState=%s\n' "$(get_val "$unit" sub dead)" ;;
                NRestarts) printf 'NRestarts=%s\n' "$(get_val "$unit" restarts 0)" ;;
                InvocationID) printf 'InvocationID=%s\n' "$(get_val "$unit" inv '')" ;;
            esac
        done
        IFS=$old_ifs
        ;;
    list-units)
        all=no
        last=""
        for arg in "$@"; do
            [ "$arg" = --all ] && all=yes
            last=$arg
        done
        if [ "$all" = yes ]; then
            if [ -f "$TEST_ROOT/list-all-fail" ] && grep -qx "$last" "$TEST_ROOT/list-all-fail"; then
                exit 1
            fi
            if unit_is_loaded "$last"; then
                printf '%s loaded %s %s stub\n' "$last" "$(get_val "$last" active inactive)" "$(get_val "$last" sub dead)"
            fi
            exit 0
        fi
        if [ -f "$TEST_ROOT/active-request-check-fail" ]; then exit 1; fi
        if [ "$CASE" = busy-stuck ] || [ -f "$TEST_ROOT/prompt-active" ]; then
            echo 'approval-queue@1.service loaded activating start-pre approval-queue'
        fi
        if [ "$CASE" = race ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.previous" ]; then
            echo approval-queue@2.service
        fi
        if [ "$CASE" = rollback-race ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.rollback" ]; then
            echo approval-queue@4.service
        fi
        ;;
    reset-failed)
        unit="$2"
        if [ -f "$TEST_ROOT/unload-before-reset" ] && grep -qx "$unit" "$TEST_ROOT/unload-before-reset"; then
            set_val "$unit" loaded no
            exit 1
        fi
        if [ -f "$TEST_ROOT/reset-fail" ] && grep -qx "$unit" "$TEST_ROOT/reset-fail"; then
            exit 1
        fi
        if ! unit_is_loaded "$unit"; then exit 1; fi
        set_val "$unit" restarts 0
        set_val "$unit" startlimit no
        if [ "$(get_val "$unit" active inactive)" = failed ]; then
            set_val "$unit" active inactive
            set_val "$unit" sub dead
        fi
        ;;
    list-jobs)
        if [ -f "$TEST_ROOT/active-request-check-fail" ]; then exit 1; fi
        if [ "$CASE" = job-stuck ]; then
            echo '5 approval-queue@3.service start running'
        elif [ -f "$TEST_ROOT/prompt-job" ]; then
            echo '5 approval-queue@1.service start running'
        fi
        ;;
    stop)
        if [ "$CASE" = failed-stop ]; then exit 1; fi
        if [ -f "$TEST_ROOT/stop-fail-restore-fail" ]; then
            set_val approval-queue-notify.service active inactive
            set_val approval-queue-notify.service sub dead
            : > "$TEST_ROOT/restore-start-fail"
            exit 1
        fi
        if [ "$CASE" = rollback-stop-fail ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.previous" ]; then
            set_val approval-queue.socket active inactive
            set_val approval-queue.socket sub dead
            exit 1
        fi
        if [ -f "$TEST_ROOT/inject-request-on-stop" ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.previous" ]; then
            if [ -f "$TEST_ROOT/seen-start-once" ]; then
                : > "$TEST_ROOT/prompt-active"
                rm -f "$TEST_ROOT/inject-request-on-stop"
            fi
        fi
        shift
        for unit in "$@"; do
            case "$unit" in
                'approval-queue@*.service')
                    if [ "$CASE" = stop-prompt-fail ]; then exit 1; fi
                    if [ "$CASE" != busy-stuck ]; then rm -f "$TEST_ROOT/prompt-active"; fi
                    if [ "$CASE" != job-stuck ]; then rm -f "$TEST_ROOT/prompt-job"; fi
                    ;;
                approval-queue.socket | approval-queue-notify.service)
                    set_val "$unit" active inactive
                    set_val "$unit" sub dead
                    set_val "$unit" loaded yes
                    ;;
            esac
        done
        ;;
    start)
        unit="$2"
        if [ -f "$TEST_ROOT/restore-start-fail" ]; then exit 1; fi
        if [ -f "$TEST_ROOT/resume-start-fail" ] && [ -f "$TEST_ROOT/seen-start-once" ]; then
            exit 1
        fi
        if [ "$(get_val "$unit" startlimit no)" = yes ]; then exit 1; fi
        is_native=no
        [ -x "$XDG_DATA_HOME/approval-queue/bin/native/aegis_command_center" ] && is_native=yes
        if [ "$is_native" = yes ]; then
            : > "$TEST_ROOT/seen-start-once"
            if [ "$CASE" = startup-error ] || [ "$CASE" = socket-start-fail ] && [ "$unit" = approval-queue.socket ]; then
                exit 1
            fi
            if [ "$CASE" = notifier-exec-fail ] && [ "$unit" = approval-queue-notify.service ]; then
                exit 1
            fi
            if [ "$CASE" = rollback-race ] || [ "$CASE" = rollback-stop-fail ]; then
                [ "$unit" = approval-queue-notify.service ] && exit 1
            fi
            if [ -f "$TEST_ROOT/native-notifier-fail" ] && [ "$unit" = approval-queue-notify.service ]; then
                exit 1
            fi
        fi
        if [ "$unit" = approval-queue.socket ]; then
            set_val "$unit" loaded yes
            set_val "$unit" active active
            set_val "$unit" sub listening
        elif [ "$unit" = approval-queue-notify.service ]; then
            if [ "$(get_val approval-queue.socket startlimit no)" = yes ]; then exit 1; fi
            set_val approval-queue.socket loaded yes
            set_val approval-queue.socket active active
            set_val approval-queue.socket sub listening
            set_val "$unit" loaded yes
            if [ "$is_native" = yes ] && [ -f "$TEST_ROOT/notifier-already-restarting" ]; then
                set_val "$unit" active activating
                set_val "$unit" sub auto-restart
                set_val "$unit" restarts 1
                set_val "$unit" startlimit yes
                set_val "$unit" inv "$(next_inv)"
            elif [ "$is_native" = yes ] && [ -f "$TEST_ROOT/notifier-restarted-before-check" ]; then
                set_val "$unit" active active
                set_val "$unit" sub running
                set_val "$unit" restarts 1
                set_val "$unit" inv "$(next_inv)"
            else
                set_val "$unit" active active
                set_val "$unit" sub running
                set_val "$unit" inv "$(next_inv)"
            fi
        fi
        if [ -f "$TEST_ROOT/accept-request-after-socket-start" ] && [ "$is_native" = yes ] && [ "$unit" = approval-queue.socket ]; then
            : > "$TEST_ROOT/prompt-active"
        fi
        ;;
esac
"#;
