import { sewAll } from "./sew.ts"

if (innerWidth <= 900) document.querySelector(".side details")?.removeAttribute("open")
sewAll()
