function historyBuffer() {
  const rows = [];
  let peak = 0;
  return {
    push(row) {
      peak = Math.max(peak, row.rss);
      rows.push(row);
      if (rows.length > 1201) rows.shift();
    },
    get peak() {
      return peak;
    },
    window(seconds) {
      const cutoff = (rows.at(-1)?.ms || 0) - seconds * 1000;
      return rows.filter((row) => row.ms >= cutoff);
    },
  };
}

function timeline(ms, seconds) {
  const end = Math.max(2000, ms);
  return [Math.max(0, end - seconds * 1000), end];
}
