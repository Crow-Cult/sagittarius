import { cn } from "cn"

/**
 * The Fathom mark. The file is ink (#242424), which holds on the light
 * background. Dark draws it in ice so it holds on deep ocean (D-201).
 */
function Logo({ className, ...props }: React.ComponentProps<"svg">) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 446.88 446.88"
      aria-hidden="true"
      {...props}
      className={cn(
        "size-7 shrink-0 fill-[#242424] dark:fill-[#EAF7FA]",
        className
      )}
    >
      <path d="M71.91,318.36c3,.04,17.55-.16,20.55-.3,211.17-9.44,298.39-61.69,354.42-149.87v91.38c-86.16,77.62-248.27,98.52-372.19,89.68,162.32,11.58,309.49,5.68,372.19-46.69v144.32h-96.38c0-18.39-7.45-35.03-19.5-47.07-12.04-12.05-28.68-19.5-47.07-19.5H0v-113.31c73.73,0,133.5-59.77,133.5-133.5S73.73,0,0,0h257.56c8.7,22.91,13.46,47.76,13.46,73.72,0,113.86-91.58,206.34-205.1,207.77,162.04-1.33,295.18-123.93,313.12-281.49h67.84v78.86c-62.8,139.04-213.14,236.76-374.97,239.5Z" />
    </svg>
  )
}

export { Logo }
