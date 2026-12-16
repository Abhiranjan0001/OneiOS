PID=$(pidof -s xnuhost)
echo "== faults/swap за 5с =="
a=$(grep -E "pgmajfault|pswpin|pswpout|allocstall" /proc/vmstat)
sleep 5
b=$(grep -E "pgmajfault|pswpin|pswpout|allocstall" /proc/vmstat)
echo "$a" > /data/local/tmp/a; echo "$b" > /data/local/tmp/b
paste /data/local/tmp/a /data/local/tmp/b | awk '{print $1, $4-$2}'
echo "== PSI =="; cat /proc/pressure/memory /proc/pressure/cpu
echo "== где время (strace -c, 5с) =="
timeout 5 strace -c -f -p $PID 2>&1 | head -25
echo "== VmSwap/Rss =="; grep -E "VmRSS|VmSwap" /proc/$PID/status
echo "== perf =="; simpleperf record -p $PID -g --duration 5 -o /data/local/tmp/p.data 2>&1 | tail -2
simpleperf report -i /data/local/tmp/p.data --sort symbol 2>&1 | head -30
