exec > /data/local/tmp/out4.txt 2>&1
BEST=0
for p in $(pidof xnuhost); do
  r=$(awk '/VmRSS/{print $2}' /proc/$p/status)
  [ "${r:-0}" -gt "$BEST" ] && BEST=$r && PID=$p
done
echo "PID=$PID RSS=${BEST}kB"
grep -E "Threads|VmSwap" /proc/$PID/status

echo "== sample syscall/wchan x30 =="
for i in $(seq 1 30); do
  for t in /proc/$PID/task/*; do
    n=$(cat $t/comm)
    case $n in xnu-cpu*) echo "$n sys=$(cut -d' ' -f1 $t/syscall) wchan=$(cat $t/wchan) st=$(cut -d' ' -f3 $t/stat)";; esac
  done
  sleep 0.1
done | sort | uniq -c | sort -rn | head -30

echo "== kernel stacks =="
for t in /proc/$PID/task/*; do
  case $(cat $t/comm) in xnu-cpu0|xnu-cpu3) echo "-- $t"; cat $t/stack;; esac
done

echo "== perf 8s =="
simpleperf record -p $PID -f 4000 -g --duration 8 -o /data/local/tmp/p2.data 2>&1 | grep Samples
simpleperf report -i /data/local/tmp/p2.data --sort comm,dso,symbol 2>&1 | head -40

echo "== maps =="
grep -E "kgsl|dmabuf|ashmem|memfd|/dev/" /proc/$PID/maps | awk '{print $1,$2,$6}' | head -30
echo "== fds =="
ls -l /proc/$PID/fd | awk '{print $NF}' | sort | uniq -c | sort -rn | head -15
echo DONE
