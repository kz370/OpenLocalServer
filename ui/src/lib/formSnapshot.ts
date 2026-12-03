/** Whether a stored form baseline already holds exactly this value for this form. */
export function sameSnapshot<T>(saved: { key: string; value: T }, key: string, value: T): boolean {
  return saved.key === key && JSON.stringify(saved.value) === JSON.stringify(value)
}
