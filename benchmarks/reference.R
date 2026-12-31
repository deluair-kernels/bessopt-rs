requests <- matrix(readBin(commandArgs(TRUE)[1], "double", n=17520), ncol=2)
durations <- seq(1,12.5,.5)
damage <- function(runs, duration) {
    stack <- numeric(length(runs)+1L)
    top <- .5
    total <- 0
    n <- 0L
    scale <- 1/duration
    for (x in runs) {
        v <- min(1,max(0,top+x*scale))
        while (n>0L) {
            d <- top-stack[n]
            if (abs(d)>abs(v-top)) break
            if (n==1L) {
                total <- total+.5*d*d
                n <- 0L
                break
            }
            total <- total+d*d
            n <- n-2L
            top <- stack[n+1L]
        }
        n <- n+1L
        stack[n] <- top
        top <- v
    }
    while (n>0L) {
        d <- top-stack[n]
        total <- total+.5*d*d
        top <- stack[n]
        n <- n-1L
    }
    total
}
screen <- function(x) {
    x <- x[x!=0]
    runs <- as.numeric(rowsum(x,cumsum(c(TRUE,diff(sign(x))!=0)),reorder=FALSE))
    vapply(durations,function(d) damage(runs,d),0.0)
}
for (rep in 1:12) {
    start <- Sys.time()
    y <- apply(requests,2,screen)
    ns <- as.numeric(difftime(Sys.time(),start,units="secs"))*1e9
    if(rep>3) cat(sprintf("%.0f",ns),sprintf("%.17g",c(y)),"\n")
}
