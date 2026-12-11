import { useFormat } from '@/lib/useFormat';

/** A short wait as people say it: 「420 毫秒」 under a second, 「1.2 秒」 from there. */
export function useSeconds(): (milliseconds: number) => string {
  const format = useFormat();
  return (milliseconds) => {
    if (milliseconds < 1000) return format.latency(milliseconds);
    return new Intl.NumberFormat(format.locale, {
      style: 'unit',
      unit: 'second',
      unitDisplay: 'short',
      maximumFractionDigits: 1,
    }).format(milliseconds / 1000);
  };
}
