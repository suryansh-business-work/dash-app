/** The rich text editor needs a layout, which jsdom lacks: tests put a plain box in its place (`vi.mock`). */
export const PlainEditor = ({ label, value, onChange, helperText }: { label: string; value: string; onChange: (html: string) => void; helperText?: string }) => (
  <label>{label}<textarea aria-label={label} value={value} onChange={(e) => onChange(e.target.value)} /><span>{helperText}</span></label>
);
