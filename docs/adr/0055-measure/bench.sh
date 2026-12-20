#!/bin/sh
# bench.sh <runs> <clv> <arguments…>: runs `clv <arguments…> --protocol kitty` so many times,
# outside tmux, its pictures to /dev/null. It prints the median, the least and the most of the wall
# time and of the CPU time (user and system), and the mean of the wall time, in milliseconds, then
# the median of the peak memory.
#
# Through a pipe, clv lays a document out for its preview page, 60 by 40 cells. With
# WINDOW="<columns> <rows>", it runs on a pseudo-terminal of that size from script(1), and lays out
# for that window; the times then include script's and the shell's, a few milliseconds.
#
# macOS's /usr/bin/time -l, which counts in steps of 10 ms, and BSD script. Over many runs, the
# mean tells times apart that are less than a step apart.
runs=$1
shift
out=$(mktemp)
i=0
while [ "$i" -lt "$runs" ]; do
    if [ -n "$WINDOW" ]; then
        set -- $WINDOW "$@"
        cols=$1 rows=$2
        shift 2
        env -u TMUX -u TMUX_PANE /usr/bin/time -l script -q /dev/null sh -c \
            "stty rows $rows cols $cols; exec \"\$@\" --protocol kitty > /dev/null 2>&1" sh "$@" </dev/null 2>&1 >/dev/null
    else
        env -u TMUX -u TMUX_PANE /usr/bin/time -l "$@" --protocol kitty 2>&1 >/dev/null
    fi | awk '/ real / { real = $1 * 1000; cpu = ($3 + $5) * 1000 } /maximum resident set size/ { rss = $1 / 1048576 } END { print real, cpu, rss }' >>"$out"
    i=$((i + 1))
done
median() { sort -n | awk '{ a[NR] = $1 } END { printf "%.0f %.0f %.0f", a[int((NR + 1) / 2)], a[1], a[NR] }'; }
wall=$(cut -d' ' -f1 "$out" | median)
mean=$(awk '{ all += $1 } END { printf "%.1f", all / NR }' "$out")
cpu=$(cut -d' ' -f2 "$out" | median)
rss=$(cut -d' ' -f3 "$out" | median | cut -d' ' -f1)
echo "wall $wall (mean $mean)  cpu $cpu  rss $rss MiB   (median least most, ms; $runs runs)"
rm -f "$out"
