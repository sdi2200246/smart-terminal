# Advanced diagnostics

echo "=== Advanced System Info ==="

# CPU load (average over last minute)
echo "CPU Load:" && sysctl -n vm.loadavg | awk '{print $1}'

# Detailed memory usage
echo "Memory Details:" && vm_stat

# Disk I/O statistics
if command -v iostat > /dev/null; then
  echo "Disk I/O:" && iostat -d 1 2
fi

# Network interfaces and if command -v ifconfig > /dev/null; then
  echo "Network Interfaces:" && ifconfig -a
fi

# Top processes by CPU usage
if command -v ps > /dev/null; then
  echo "Top CPU consuming processes:" && ps -Ao pid,comm,%cpu --sort=-%cpu | head -n 10
fi
